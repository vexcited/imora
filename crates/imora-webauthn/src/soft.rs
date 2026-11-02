use ciborium::Value as Cbor;
use rand::Rng;
use serde_json::{Value, json};

use crate::{base64url, from_base64url, sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Es256,
    EdDsa,
    MlDsa44,
}

impl Algorithm {
    fn cose(self) -> i64 {
        match self {
            Self::Es256 => -7,
            Self::EdDsa => -8,
            Self::MlDsa44 => -48,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attestation {
    None,
    PackedSelf,
    /// packed with an `x5c` chain of one certificate whose p-256 key signs.
    PackedFull,
}

struct Credential {
    id: Vec<u8>,
    rp_id: String,
    user_handle: Vec<u8>,
    seed: [u8; 32],
    counter: u32,
}

/// a platform authenticator in software: discoverable credentials, user verification on every
/// ceremony and the attestation formats browsers send when none is asked for.
pub struct Authenticator {
    pub algorithm: Algorithm,
    pub attestation: Attestation,
    pub aaguid: [u8; 16],
    /// a synced passkey, backup eligible and backed up.
    pub synced: bool,
    /// whether the signature counter goes up, synced passkeys keep it at 0.
    pub counts: bool,
    /// the der certificate and p-256 scalar of [`Attestation::PackedFull`].
    pub certificate: Option<(Vec<u8>, [u8; 32])>,
    credentials: Vec<Credential>,
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    rand::rng().fill_bytes(&mut bytes);
    bytes
}

fn cbor(value: &Cbor) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::into_writer(value, &mut out).expect("cbor encodes into a vec");
    out
}

fn int(value: i64) -> Cbor {
    Cbor::Integer(value.into())
}

impl Authenticator {
    pub fn new(algorithm: Algorithm, attestation: Attestation) -> Self {
        Self {
            algorithm,
            attestation,
            aaguid: [0; 16],
            synced: true,
            counts: false,
            certificate: None,
            credentials: Vec::new(),
        }
    }

    fn cose_key(&self, seed: &[u8; 32]) -> Vec<u8> {
        let map = match self.algorithm {
            Algorithm::Es256 => {
                let key = p256::ecdsa::SigningKey::from_bytes(seed.into()).expect("a valid p-256 scalar");
                let point = key.verifying_key().to_encoded_point(false);
                vec![
                    (int(1), int(2)),
                    (int(3), int(-7)),
                    (int(-1), int(1)),
                    (int(-2), Cbor::Bytes(point.x().expect("uncompressed").to_vec())),
                    (int(-3), Cbor::Bytes(point.y().expect("uncompressed").to_vec())),
                ]
            }
            Algorithm::EdDsa => {
                let key = ed25519_dalek::SigningKey::from_bytes(seed);
                vec![
                    (int(1), int(1)),
                    (int(3), int(-8)),
                    (int(-1), int(6)),
                    (int(-2), Cbor::Bytes(key.verifying_key().to_bytes().to_vec())),
                ]
            }
            Algorithm::MlDsa44 => {
                let key = ml_dsa::SigningKey::<ml_dsa::MlDsa44>::from_seed(&(*seed).into());
                use ml_dsa::signature::Keypair;
                vec![
                    (int(1), int(7)),
                    (int(3), int(-48)),
                    (int(-1), Cbor::Bytes(key.verifying_key().encode().to_vec())),
                ]
            }
        };
        cbor(&Cbor::Map(map))
    }

    fn sign(&self, seed: &[u8; 32], data: &[u8]) -> Vec<u8> {
        match self.algorithm {
            Algorithm::Es256 => {
                use p256::ecdsa::signature::Signer;
                let key = p256::ecdsa::SigningKey::from_bytes(seed.into()).expect("a valid p-256 scalar");
                let signature: p256::ecdsa::Signature = key.sign(data);
                signature.to_der().as_bytes().to_vec()
            }
            Algorithm::EdDsa => {
                use ed25519_dalek::Signer;
                ed25519_dalek::SigningKey::from_bytes(seed).sign(data).to_bytes().to_vec()
            }
            Algorithm::MlDsa44 => {
                use ml_dsa::signature::Signer;
                let key = ml_dsa::SigningKey::<ml_dsa::MlDsa44>::from_seed(&(*seed).into());
                key.sign(data).encode().to_vec()
            }
        }
    }

    fn flags(&self, attested: bool) -> u8 {
        let mut flags = 0b0000_0101;
        if self.synced {
            flags |= 0b0001_1000;
        }
        if attested {
            flags |= 0b0100_0000;
        }
        flags
    }

    /// `navigator.credentials.create` then `startRegistration`'s json, for `options` from the server.
    pub fn register(&mut self, options: &Value, origin: &str) -> Value {
        let offered = options["pubKeyCredParams"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|param| param["alg"] == self.algorithm.cose());
        assert!(offered, "the server does not offer {:?}", self.algorithm);
        let seed = loop {
            let seed = random::<32>();
            if self.algorithm != Algorithm::Es256 || p256::ecdsa::SigningKey::from_bytes((&seed).into()).is_ok() {
                break seed;
            }
        };
        self.attest(options, origin, random::<16>().to_vec(), seed, true)
    }

    /// registers the last passkey again, which a server must refuse.
    pub fn register_again(&mut self, options: &Value, origin: &str) -> Value {
        let last = self.credentials.last().expect("a passkey to register again");
        let (id, seed) = (last.id.clone(), last.seed);
        self.attest(options, origin, id, seed, false)
    }

    fn attest(&mut self, options: &Value, origin: &str, id: Vec<u8>, seed: [u8; 32], keep: bool) -> Value {
        let rp_id = options["rp"]["id"].as_str().expect("rp.id").to_owned();
        let user_handle = from_base64url(options["user"]["id"].as_str().expect("user.id")).expect("base64url user.id");
        let client_data = json!({
            "type": "webauthn.create",
            "challenge": options["challenge"],
            "origin": origin,
            "crossOrigin": false
        })
        .to_string();

        let mut auth_data = sha256(rp_id.as_bytes());
        auth_data.push(self.flags(true));
        auth_data.extend(0u32.to_be_bytes());
        auth_data.extend(self.aaguid);
        auth_data.extend((id.len() as u16).to_be_bytes());
        auth_data.extend(&id);
        auth_data.extend(self.cose_key(&seed));

        let att_stmt = match self.attestation {
            Attestation::None => Cbor::Map(Vec::new()),
            Attestation::PackedSelf => {
                let signed = [auth_data.as_slice(), &sha256(client_data.as_bytes())].concat();
                Cbor::Map(vec![
                    (Cbor::Text("alg".into()), int(self.algorithm.cose())),
                    (Cbor::Text("sig".into()), Cbor::Bytes(self.sign(&seed, &signed))),
                ])
            }
            Attestation::PackedFull => {
                use p256::ecdsa::signature::Signer;
                let (der, scalar) = self.certificate.clone().expect("a certificate for full attestation");
                let key = p256::ecdsa::SigningKey::from_bytes((&scalar).into()).expect("a valid p-256 scalar");
                let signed = [auth_data.as_slice(), &sha256(client_data.as_bytes())].concat();
                let signature: p256::ecdsa::Signature = key.sign(&signed);
                Cbor::Map(vec![
                    (Cbor::Text("alg".into()), int(-7)),
                    (Cbor::Text("sig".into()), Cbor::Bytes(signature.to_der().as_bytes().to_vec())),
                    (Cbor::Text("x5c".into()), Cbor::Array(vec![Cbor::Bytes(der)])),
                ])
            }
        };
        let fmt = if self.attestation == Attestation::None { "none" } else { "packed" };
        let attestation_object = cbor(&Cbor::Map(vec![
            (Cbor::Text("fmt".into()), Cbor::Text(fmt.into())),
            (Cbor::Text("attStmt".into()), att_stmt),
            (Cbor::Text("authData".into()), Cbor::Bytes(auth_data.clone())),
        ]));

        if keep {
            self.credentials.push(Credential { id: id.clone(), rp_id, user_handle, seed, counter: 0 });
        }
        json!({
            "id": base64url(&id),
            "rawId": base64url(&id),
            "response": {
                "attestationObject": base64url(&attestation_object),
                "clientDataJSON": base64url(client_data.as_bytes()),
                "transports": ["hybrid", "internal"],
                "publicKeyAlgorithm": self.algorithm.cose(),
                "authenticatorData": base64url(&auth_data)
            },
            "type": "public-key",
            "clientExtensionResults": { "credProps": { "rk": true } },
            "authenticatorAttachment": "platform"
        })
    }

    /// `navigator.credentials.get` then `startAuthentication`'s json, with the last passkey of the
    /// relying party.
    pub fn authenticate(&mut self, options: &Value, origin: &str) -> Value {
        let rp_id = options["rpId"].as_str().expect("rpId").to_owned();
        let flags = self.flags(false);
        let counts = self.counts;
        let index = self.credentials.iter().rposition(|cred| cred.rp_id == rp_id).expect("a passkey for the rp");
        if counts {
            self.credentials[index].counter += 1;
        }
        let credential = &self.credentials[index];
        let client_data = json!({
            "type": "webauthn.get",
            "challenge": options["challenge"],
            "origin": origin,
            "crossOrigin": false
        })
        .to_string();
        let mut auth_data = sha256(rp_id.as_bytes());
        auth_data.push(flags);
        auth_data.extend(credential.counter.to_be_bytes());
        let signed = [auth_data.as_slice(), &sha256(client_data.as_bytes())].concat();
        let signature = self.sign(&credential.seed, &signed);
        json!({
            "id": base64url(&credential.id),
            "rawId": base64url(&credential.id),
            "response": {
                "authenticatorData": base64url(&auth_data),
                "clientDataJSON": base64url(client_data.as_bytes()),
                "signature": base64url(&signature),
                "userHandle": base64url(&credential.user_handle)
            },
            "type": "public-key",
            "clientExtensionResults": {},
            "authenticatorAttachment": "platform"
        })
    }
}
