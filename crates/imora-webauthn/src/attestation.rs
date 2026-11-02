use ciborium::Value;

use crate::{Result, cbor, cose, error};

pub struct Statement<'a> {
    pub fmt: &'a str,
    pub att_stmt: &'a Value,
    pub auth_data: &'a [u8],
    pub client_data_hash: &'a [u8],
    pub credential_id: &'a [u8],
    pub credential_public_key: &'a [u8],
    pub rp_id_hash: &'a [u8],
    pub aaguid: &'a [u8],
}

/// the attestation formats simplewebauthn verifies. browsers asked for `none` attestation send `none`
/// or `packed` self attestation, the certificate chains of the vendor formats are not ported.
pub fn verify(statement: &Statement<'_>) -> Result<bool> {
    match statement.fmt {
        "none" => {
            if statement.att_stmt.as_map().is_some_and(|map| !map.is_empty()) {
                return error("None attestation had unexpected attestation statement");
            }
            Ok(true)
        }
        "packed" => packed(statement),
        "fido-u2f" => fido_u2f(statement),
        "android-safetynet" | "android-key" | "tpm" | "apple" => {
            error(format!("Attestation format {} is not supported", statement.fmt))
        }
        other => error(format!("Unsupported Attestation Format: {other}")),
    }
}

fn certificates(att_stmt: &Value) -> Option<Vec<&[u8]>> {
    let list = cbor::text_key(att_stmt, "x5c")?.as_array()?;
    Some(list.iter().filter_map(|cert| cert.as_bytes().map(Vec::as_slice)).collect())
}

/// `verifyAttestationPacked`, without metadata statements or root certificates like immich runs it.
fn packed(statement: &Statement<'_>) -> Result<bool> {
    let att_stmt = statement.att_stmt;
    let sig = cbor::text_key(att_stmt, "sig").filter(|sig| cbor::truthy(Some(sig)));
    let alg = cbor::text_key(att_stmt, "alg").filter(|alg| cbor::truthy(Some(alg)));
    let Some(sig) = sig.and_then(Value::as_bytes) else {
        return error("No attestation signature provided in attestation statement (Packed)");
    };
    let Some(alg) = alg else { return error("Attestation statement did not contain alg (Packed)") };
    let Some(alg) = cbor::as_int(alg).filter(|alg| cose::is_alg(*alg)) else {
        return error(format!("Attestation statement contained invalid alg {alg:?} (Packed)"));
    };
    let signature_base = [statement.auth_data, statement.client_data_hash].concat();

    if let Some(x5c) = certificates(att_stmt) {
        let Some(leaf) = x5c.first() else { return error("Attestation certificate was missing (Packed|Full)") };
        check_packed_certificate(leaf, statement.aaguid)?;
        return cose::Key::from_certificate(leaf)?.verify(sig, &signature_base, Some(alg));
    }

    cose::Key::decode(statement.credential_public_key)?.verify(sig, &signature_base, Some(alg))
}

/// the requirements packed attestation puts on its leaf certificate, then `validateExtFIDOGenCEAAGUID`.
fn check_packed_certificate(der: &[u8], aaguid: &[u8]) -> Result<()> {
    use x509_cert::{
        Certificate,
        certificate::Version,
        der::{Decode, asn1::OctetString, oid::db::rfc5280},
        ext::pkix::BasicConstraints,
    };
    const AAGUID_EXTENSION: x509_cert::der::asn1::ObjectIdentifier =
        x509_cert::der::asn1::ObjectIdentifier::new_unwrap("1.3.6.1.4.1.45724.1.1.4");

    let Ok(cert) = Certificate::from_der(der) else { return error("Could not parse the attestation certificate") };
    let tbs = &cert.tbs_certificate;

    let (mut c, mut o, mut ou, mut cn) = (None, None, None, None);
    for rdn in tbs.subject.0.iter() {
        let Some(attribute) = rdn.0.iter().next() else { continue };
        let text = String::from_utf8_lossy(attribute.value.value()).into_owned();
        match attribute.oid.to_string().as_str() {
            "2.5.4.6" => c = Some(text),
            "2.5.4.10" => o = Some(text),
            "2.5.4.11" => ou = Some(text),
            "2.5.4.3" => cn = Some(text),
            _ => {}
        }
    }
    if ou.as_deref() != Some("Authenticator Attestation") {
        return error("Certificate OU was not \"Authenticator Attestation\" (Packed|Full)");
    }
    if cn.as_deref().is_none_or(str::is_empty) {
        return error("Certificate CN was empty (Packed|Full)");
    }
    if o.as_deref().is_none_or(str::is_empty) {
        return error("Certificate O was empty (Packed|Full)");
    }
    if c.as_deref().is_none_or(|c| c.encode_utf16().count() != 2) {
        return error("Certificate C was not two-character ISO 3166 code (Packed|Full)");
    }

    let extensions = tbs.extensions.as_deref().unwrap_or_default();
    let ca = extensions
        .iter()
        .filter(|ext| ext.extn_id == rfc5280::ID_CE_BASIC_CONSTRAINTS)
        .filter_map(|ext| BasicConstraints::from_der(ext.extn_value.as_bytes()).ok())
        .any(|constraints| constraints.ca);
    if ca {
        return error("Certificate basic constraints CA was not `false` (Packed|Full)");
    }
    if tbs.version != Version::V3 {
        return error("Certificate version was not `3` (ASN.1 value of 2) (Packed|Full)");
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    if tbs.validity.not_before.to_unix_duration() > now {
        return error("Certificate not good before its validity (Packed|Full)");
    }
    if tbs.validity.not_after.to_unix_duration() < now {
        return error("Certificate not good after its validity (Packed|Full)");
    }

    if let Some(ext) = extensions.iter().find(|ext| ext.extn_id == AAGUID_EXTENSION) {
        let Ok(value) = OctetString::from_der(ext.extn_value.as_bytes()) else {
            return error("Certificate extension id-fido-gen-ce-aaguid could not be parsed (Packed|Full)");
        };
        if value.as_bytes() != aaguid {
            return error(
                "Certificate extension id-fido-gen-ce-aaguid (1.3.6.1.4.1.45724.1.1.4) was present but not equal to attestation statement AAGUID (Packed|Full)",
            );
        }
    }
    Ok(())
}

/// `verifyAttestationFIDOU2F`.
fn fido_u2f(statement: &Statement<'_>) -> Result<bool> {
    let key = cose::Key::decode(statement.credential_public_key)?;
    let Some(x) = key.x().filter(|x| !x.is_empty()) else { return error("COSE public key was missing x") };
    let mut public_key = vec![0x04];
    public_key.extend_from_slice(x);
    public_key.extend_from_slice(key.y().unwrap_or_default());
    let signature_base =
        [&[0u8][..], statement.rp_id_hash, statement.client_data_hash, statement.credential_id, &public_key].concat();

    let x5c = certificates(statement.att_stmt);
    let Some(leaf) = x5c.as_ref().and_then(|list| list.first()) else {
        return error("No attestation certificate provided in attestation statement (FIDOU2F)");
    };
    let sig = cbor::text_key(statement.att_stmt, "sig").filter(|sig| cbor::truthy(Some(sig)));
    let Some(sig) = sig.and_then(Value::as_bytes) else {
        return error("No attestation signature provided in attestation statement (FIDOU2F)");
    };
    if statement.aaguid.iter().any(|b| *b != 0) {
        return error("AAGUID was not expected value");
    }
    cose::Key::from_certificate(leaf)?.verify(sig, &signature_base, Some(cose::ES256))
}
