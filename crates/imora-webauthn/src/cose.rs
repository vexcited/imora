use ciborium::Value;
use ed25519_dalek::Verifier as _;
use rsa::{BigUint, Pkcs1v15Sign, RsaPublicKey};
use sha2::Digest;

use crate::{Result, cbor, error};

const KTY_OKP: i64 = 1;
const KTY_EC2: i64 = 2;
const KTY_RSA: i64 = 3;
const KTY_AKP: i64 = 7;

const CRV_P256: i64 = 1;
const CRV_P384: i64 = 2;
const CRV_P521: i64 = 3;
const CRV_ED25519: i64 = 6;
const CRV_SECP256K1: i64 = 8;

pub const ES256: i64 = -7;
pub const ES384: i64 = -35;
pub const RS256: i64 = -257;
const ML_DSA_44: i64 = -48;
const ML_DSA_65: i64 = -49;
const ML_DSA_87: i64 = -50;

/// `COSEALG`, what `isCOSEAlg` accepts.
const ALGORITHMS: [i64; 15] = [-7, -8, -35, -36, -37, -38, -39, -47, -48, -49, -50, -257, -258, -259, -65535];

pub fn is_alg(alg: i64) -> bool {
    ALGORITHMS.contains(&alg)
}

/// a cose public key, as the decoded map or as a key taken out of a certificate.
#[derive(Default)]
pub struct Key {
    kty: Option<Value>,
    alg: Option<Value>,
    /// `crv` for EC2 and OKP keys, `n` for RSA ones and `pub` for AKP ones.
    minus_one: Option<Value>,
    /// `x` for EC2 and OKP keys, `e` for RSA ones.
    minus_two: Option<Value>,
    y: Option<Value>,
}

impl Key {
    /// `decodeCredentialPublicKey`.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let (map, _) = cbor::decode_first(bytes)?;
        let get = |key| cbor::int_key(&map, key).cloned();
        Ok(Self { kty: get(1), alg: get(3), minus_one: get(-1), minus_two: get(-2), y: get(-3) })
    }

    /// the `alg` when it is a number, as `typeof alg === 'number'` checks.
    pub fn alg(&self) -> Option<i64> {
        self.alg.as_ref().and_then(cbor::as_int)
    }

    pub fn x(&self) -> Option<&[u8]> {
        self.minus_two.as_ref().and_then(Value::as_bytes).map(Vec::as_slice)
    }

    pub fn y(&self) -> Option<&[u8]> {
        self.y.as_ref().and_then(Value::as_bytes).map(Vec::as_slice)
    }

    fn int(value: &Option<Value>) -> Option<i64> {
        value.as_ref().and_then(cbor::as_int)
    }

    fn bytes(value: &Option<Value>) -> Option<&[u8]> {
        value.as_ref().and_then(Value::as_bytes).map(Vec::as_slice)
    }

    fn show(value: &Option<Value>) -> String {
        match value {
            None => "undefined".into(),
            Some(Value::Integer(i)) => i128::from(*i).to_string(),
            Some(Value::Text(t)) => t.clone(),
            Some(other) => format!("{other:?}"),
        }
    }

    /// `convertX509PublicKeyToCOSE`.
    pub fn from_certificate(der: &[u8]) -> Result<Self> {
        use x509_cert::der::{Decode, asn1::ObjectIdentifier};
        const EC_PUBLIC_KEY: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
        const SECP256R1: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
        const SECP384R1: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");
        const RSA_ENCRYPTION: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
        const ML_DSA: [(ObjectIdentifier, i64); 3] = [
            (ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.3.17"), ML_DSA_44),
            (ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.3.18"), ML_DSA_65),
            (ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.3.19"), ML_DSA_87),
        ];

        let Ok(cert) = x509_cert::Certificate::from_der(der) else {
            return error("Could not parse the attestation certificate");
        };
        let info = &cert.tbs_certificate.subject_public_key_info;
        let id = info.algorithm.oid;
        let key_bytes = info.subject_public_key.raw_bytes();
        if id == EC_PUBLIC_KEY {
            let Some(parameters) = &info.algorithm.parameters else {
                return error("Certificate public key was missing parameters (EC2)");
            };
            let Ok(curve) = parameters.decode_as::<ObjectIdentifier>() else {
                return error("Certificate public key was missing parameters (EC2)");
            };
            let (alg, crv) = match curve {
                c if c == SECP256R1 => (ES256, CRV_P256),
                c if c == SECP384R1 => (ES384, CRV_P384),
                other => return error(format!("Certificate public key contained unexpected namedCurve {other} (EC2)")),
            };
            if key_bytes.first() != Some(&0x04) {
                return error("TODO: Figure out how to handle public keys in \"compressed form\"");
            }
            let half = (key_bytes.len() - 1) / 2;
            return Ok(Self {
                kty: Some(Value::from(KTY_EC2)),
                alg: Some(Value::from(alg)),
                minus_one: Some(Value::from(crv)),
                minus_two: Some(Value::Bytes(key_bytes[1..1 + half].to_vec())),
                y: Some(Value::Bytes(key_bytes[1 + half..].to_vec())),
            });
        }
        if id == RSA_ENCRYPTION {
            let Ok(key) = <rsa::pkcs1::RsaPublicKey as rsa::pkcs1::der::Decode>::from_der(key_bytes) else {
                return error("Could not parse the certificate RSA public key");
            };
            return Ok(Self {
                kty: Some(Value::from(KTY_RSA)),
                alg: Some(Value::from(RS256)),
                minus_one: Some(Value::Bytes(key.modulus.as_bytes().to_vec())),
                minus_two: Some(Value::Bytes(key.public_exponent.as_bytes().to_vec())),
                y: None,
            });
        }
        if let Some((_, alg)) = ML_DSA.iter().find(|(oid, _)| *oid == id) {
            return Ok(Self {
                kty: Some(Value::from(KTY_AKP)),
                alg: Some(Value::from(*alg)),
                minus_one: Some(Value::Bytes(key_bytes.to_vec())),
                ..Self::default()
            });
        }
        error(format!("Certificate public key contained unexpected algorithm ID {id}"))
    }

    /// `isoCrypto.verify`, `hash_override` standing for the attestation statement's `alg`.
    pub fn verify(&self, signature: &[u8], data: &[u8], hash_override: Option<i64>) -> Result<bool> {
        match Self::int(&self.kty) {
            Some(KTY_EC2) => {
                let crv = Self::int(&self.minus_one);
                if !crv.is_some_and(|crv| [CRV_P256, CRV_P384, CRV_P521, CRV_ED25519, CRV_SECP256K1].contains(&crv)) {
                    return error(format!("unknown COSE curve {}", Self::show(&self.minus_one)));
                }
                let crv = crv.unwrap_or_default();
                let signature = unwrap_ec2_signature(signature, crv)?;
                self.verify_ec2(crv, &signature, data, hash_override)
            }
            Some(KTY_RSA) => self.verify_rsa(signature, data, hash_override),
            Some(KTY_OKP) => self.verify_okp(signature, data),
            Some(KTY_AKP) => self.verify_akp(signature, data),
            _ => error(format!(
                "Signature verification with public key of kty {} is not supported by this method",
                Self::show(&self.kty)
            )),
        }
    }

    /// the alg must be set, then be a known cose algorithm.
    fn checked_alg(&self, kind: &str) -> Result<i64> {
        if !cbor::truthy(self.alg.as_ref()) {
            return error(format!("Public key was missing alg ({kind})"));
        }
        match self.alg().filter(|alg| is_alg(*alg)) {
            Some(alg) => Ok(alg),
            None => error(format!("Public key had invalid alg {} ({kind})", Self::show(&self.alg))),
        }
    }

    fn verify_ec2(&self, crv: i64, signature: &[u8], data: &[u8], hash_override: Option<i64>) -> Result<bool> {
        if !cbor::truthy(self.alg.as_ref()) {
            return error("Public key was missing alg (EC2)");
        }
        let (Some(x), Some(y)) = (Self::bytes(&self.minus_two), Self::bytes(&self.y)) else {
            return error(if self.minus_two.is_none() {
                "Public key was missing x (EC2)"
            } else {
                "Public key was missing y (EC2)"
            });
        };
        let mut digest = hash(self.alg().unwrap_or_default(), data)?;
        if let Some(alg) = hash_override {
            digest = hash(alg, data)?;
        }
        match crv {
            CRV_P256 => {
                use p256::ecdsa::{Signature, VerifyingKey, signature::hazmat::PrehashVerifier};
                let key = (x.len() == 32 && y.len() == 32)
                    .then(|| p256::EncodedPoint::from_affine_coordinates(x.into(), y.into(), false))
                    .and_then(|point| VerifyingKey::from_encoded_point(&point).ok());
                let Some(key) = key else { return error("Could not import the EC2 public key") };
                Ok(Signature::from_slice(signature).is_ok_and(|sig| key.verify_prehash(&digest, &sig).is_ok()))
            }
            CRV_P384 => {
                use p384::ecdsa::{Signature, VerifyingKey, signature::hazmat::PrehashVerifier};
                let key = (x.len() == 48 && y.len() == 48)
                    .then(|| p384::EncodedPoint::from_affine_coordinates(x.into(), y.into(), false))
                    .and_then(|point| VerifyingKey::from_encoded_point(&point).ok());
                let Some(key) = key else { return error("Could not import the EC2 public key") };
                Ok(Signature::from_slice(signature).is_ok_and(|sig| key.verify_prehash(&digest, &sig).is_ok()))
            }
            CRV_P521 => error("P-521 keys are not supported"),
            other => error(format!("Unexpected COSE crv value of {other} (EC2)")),
        }
    }

    fn verify_rsa(&self, signature: &[u8], data: &[u8], hash_override: Option<i64>) -> Result<bool> {
        let alg = self.checked_alg("RSA")?;
        let (Some(n), Some(e)) = (Self::bytes(&self.minus_one), Self::bytes(&self.minus_two)) else {
            return error(if self.minus_one.is_none() {
                "Public key was missing n (RSA)"
            } else {
                "Public key was missing e (RSA)"
            });
        };
        let mut digest = hash(alg, data)?;
        if let Some(alg) = hash_override {
            digest = hash(alg, data)?;
        }
        if ![RS256, -258, -259, -65535].contains(&alg) {
            return error(format!("Unexpected RSA key algorithm {alg}"));
        }
        let Ok(key) = RsaPublicKey::new_with_max_size(BigUint::from_bytes_be(n), BigUint::from_bytes_be(e), 16_384)
        else {
            return error("Could not import the RSA public key");
        };
        let scheme = Pkcs1v15Sign { hash_len: Some(digest.len()), prefix: digest_info_prefix(digest.len()).into() };
        Ok(key.verify(scheme, &digest, signature).is_ok())
    }

    fn verify_okp(&self, signature: &[u8], data: &[u8]) -> Result<bool> {
        self.checked_alg("OKP")?;
        if !cbor::truthy(self.minus_one.as_ref()) {
            return error("Public key was missing crv (OKP)");
        }
        let Some(x) = Self::bytes(&self.minus_two) else { return error("Public key was missing x (OKP)") };
        if Self::int(&self.minus_one) != Some(CRV_ED25519) {
            return error(format!("Unexpected COSE crv value of {} (OKP)", Self::show(&self.minus_one)));
        }
        let key = <[u8; 32]>::try_from(x).ok().and_then(|x| ed25519_dalek::VerifyingKey::from_bytes(&x).ok());
        let Some(key) = key else { return error("Could not import the OKP public key") };
        let Ok(signature) = ed25519_dalek::Signature::from_slice(signature) else { return Ok(false) };
        Ok(key.verify(data, &signature).is_ok())
    }

    fn verify_akp(&self, signature: &[u8], data: &[u8]) -> Result<bool> {
        let alg = self.checked_alg("AKP")?;
        let Some(public) = Self::bytes(&self.minus_one) else { return error("Public key was missing pub (AKP)") };
        match alg {
            ML_DSA_44 => verify_ml_dsa::<ml_dsa::MlDsa44>(public, signature, data),
            ML_DSA_65 => verify_ml_dsa::<ml_dsa::MlDsa65>(public, signature, data),
            ML_DSA_87 => verify_ml_dsa::<ml_dsa::MlDsa87>(public, signature, data),
            other => error(format!("Could not import the AKP public key with alg {other}")),
        }
    }
}

fn verify_ml_dsa<P: ml_dsa::MlDsaParams>(public: &[u8], signature: &[u8], data: &[u8]) -> Result<bool> {
    use ml_dsa::{EncodedSignature, EncodedVerifyingKey, Signature, VerifyingKey, signature::Verifier};
    let Ok(encoded) = EncodedVerifyingKey::<P>::try_from(public) else {
        return error("Could not import the AKP public key");
    };
    let key = VerifyingKey::<P>::decode(&encoded);
    let signature = EncodedSignature::<P>::try_from(signature).ok().and_then(|sig| Signature::<P>::decode(&sig));
    Ok(signature.is_some_and(|sig| key.verify(data, &sig).is_ok()))
}

/// `mapCoseAlgToWebCryptoHashAlgName`, then the digest of `data`.
fn hash(alg: i64, data: &[u8]) -> Result<Vec<u8>> {
    Ok(match alg {
        -65535 => sha1::Sha1::digest(data).to_vec(),
        -7 | -37 | -257 => sha2::Sha256::digest(data).to_vec(),
        -35 | -38 | -258 => sha2::Sha384::digest(data).to_vec(),
        -36 | -39 | -259 | -8 => sha2::Sha512::digest(data).to_vec(),
        other => return error(format!("Could not map COSE alg value of {other} to a WebCrypto hash alg name")),
    })
}

/// the `DigestInfo` that pkcs #1 v1.5 puts before a digest of this length.
fn digest_info_prefix(length: usize) -> &'static [u8] {
    match length {
        20 => &[0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14],
        32 => &[
            0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04,
            0x20,
        ],
        48 => &[
            0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02, 0x05, 0x00, 0x04,
            0x30,
        ],
        _ => &[
            0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05, 0x00, 0x04,
            0x40,
        ],
    }
}

/// `unwrapEC2Signature`: the der `ECDSASigValue` as the fixed size `r || s` webcrypto verifies.
fn unwrap_ec2_signature(signature: &[u8], crv: i64) -> Result<Vec<u8>> {
    let length = match crv {
        CRV_P256 => 32,
        CRV_P384 => 48,
        CRV_P521 => 66,
        other => return error(format!("Unexpected COSE crv value of {other} (EC2)")),
    };
    let Some((r, s)) = parse_ecdsa_der(signature) else { return error("Could not parse the ECDSA signature") };
    let mut out = normalize(r, length)?;
    out.extend(normalize(s, length)?);
    Ok(out)
}

fn normalize(bytes: &[u8], length: usize) -> Result<Vec<u8>> {
    if bytes.len() < length {
        let mut padded = vec![0; length - bytes.len()];
        padded.extend_from_slice(bytes);
        Ok(padded)
    } else if bytes.len() == length {
        Ok(bytes.to_vec())
    } else if bytes.len() == length + 1 && bytes[0] == 0 && bytes[1] & 0x80 == 0x80 {
        Ok(bytes[1..].to_vec())
    } else {
        error(format!("Invalid signature component length {}, expected {length}", bytes.len()))
    }
}

/// `SEQUENCE { INTEGER r, INTEGER s }`.
fn parse_ecdsa_der(der: &[u8]) -> Option<(&[u8], &[u8])> {
    fn element(input: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
        let (&first, rest) = input.split_first()?;
        if first != tag {
            return None;
        }
        let (&len, rest) = rest.split_first()?;
        let (len, rest) = if len < 0x80 {
            (usize::from(len), rest)
        } else {
            let count = usize::from(len & 0x7f);
            if count == 0 || count > 2 || rest.len() < count {
                return None;
            }
            let len = rest[..count].iter().fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
            (len, &rest[count..])
        };
        (rest.len() >= len).then(|| (&rest[..len], &rest[len..]))
    }
    let (sequence, _) = element(der, 0x30)?;
    let (r, rest) = element(sequence, 0x02)?;
    let (s, _) = element(rest, 0x02)?;
    Some((r, s))
}
