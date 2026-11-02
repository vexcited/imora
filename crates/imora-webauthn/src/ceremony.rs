use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::{
    ExistingCredential, RegistrationRequest, StoredCredential, VerifiedRegistration, authentication_options, base64url,
    cose, registration_options,
    soft::{Algorithm, Attestation, Authenticator},
    verify_authentication, verify_registration,
};

const ORIGIN: &str = "https://photos.example.com";
const RP_ID: &str = "photos.example.com";
const USER_ID: &str = "609feb56-6739-46d7-a93b-84ff0db5e491";

/// the `auth_challenge` table: a challenge verifies once.
#[derive(Clone, Default)]
struct Challenges(Arc<Mutex<Vec<String>>>);

impl Challenges {
    fn issue(&self, options: &Value) {
        self.0.lock().unwrap().push(options["challenge"].as_str().unwrap().to_owned());
    }

    fn consume(&self) -> impl FnOnce(String) -> std::future::Ready<bool> + use<> {
        let list = self.0.clone();
        move |challenge| {
            let mut list = list.lock().unwrap();
            let found = list.iter().position(|c| *c == challenge);
            std::future::ready(found.map(|i| list.remove(i)).is_some())
        }
    }
}

fn origins() -> Vec<String> {
    vec![ORIGIN.to_owned()]
}

async fn register(authenticator: &mut Authenticator, challenges: &Challenges) -> crate::Result<VerifiedRegistration> {
    let options = registration_options(RegistrationRequest {
        rp_name: "Imora",
        rp_id: RP_ID,
        user_id: USER_ID.as_bytes(),
        user_name: "admin@example.com",
        user_display_name: "Admin",
        exclude_credentials: Vec::new(),
    });
    challenges.issue(&options);
    let response = authenticator.register(&options, ORIGIN);
    verify_registration(&response, challenges.consume(), &origins(), RP_ID).await
}

async fn login(
    authenticator: &mut Authenticator,
    challenges: &Challenges,
    registered: &VerifiedRegistration,
    counter: i64,
) -> crate::Result<u32> {
    let options = authentication_options(RP_ID);
    challenges.issue(&options);
    let response = authenticator.authenticate(&options, ORIGIN);
    assert_eq!(response["id"], registered.credential_id);
    assert_eq!(
        crate::from_base64url(response["response"]["userHandle"].as_str().unwrap()).unwrap(),
        USER_ID.as_bytes()
    );
    let stored = StoredCredential { public_key: &registered.public_key, counter };
    verify_authentication(&response, challenges.consume(), &origins(), RP_ID, stored).await
}

#[tokio::test]
async fn registers_and_logs_in_with_every_algorithm_and_format() {
    for algorithm in [Algorithm::Es256, Algorithm::EdDsa, Algorithm::MlDsa44] {
        for attestation in [Attestation::None, Attestation::PackedSelf] {
            let challenges = Challenges::default();
            let mut authenticator = Authenticator::new(algorithm, attestation);
            authenticator.aaguid = *uuid_bytes("fbfc3007-154e-4ecc-8c0b-6e020557d7bd");
            let registered = register(&mut authenticator, &challenges).await.unwrap();
            assert_eq!(registered.aaguid, "fbfc3007-154e-4ecc-8c0b-6e020557d7bd");
            assert_eq!(registered.device_type, "multiDevice");
            assert!(registered.backed_up);
            assert_eq!(registered.transports, ["hybrid", "internal"]);
            assert_eq!(registered.counter, 0);
            assert_eq!(cose::Key::decode(&registered.public_key).unwrap().alg(), Some(algorithm_id(algorithm)));
            assert_eq!(login(&mut authenticator, &challenges, &registered, 0).await, Ok(0), "{algorithm:?}");
            assert!(challenges.0.lock().unwrap().is_empty());
        }
    }
}

#[tokio::test]
async fn verifies_full_packed_attestation() {
    let challenges = Challenges::default();
    let mut authenticator = Authenticator::new(Algorithm::Es256, Attestation::PackedFull);
    authenticator.aaguid =
        [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00];
    authenticator.certificate = Some((include_bytes!("testdata/attestation.der").to_vec(), ATTESTATION_KEY));
    let registered = register(&mut authenticator, &challenges).await.unwrap();
    assert_eq!(registered.fmt, "packed");

    // the certificate names another authenticator model than the credential.
    let challenges = Challenges::default();
    authenticator.aaguid = [0; 16];
    let error = register(&mut authenticator, &challenges).await.unwrap_err();
    assert!(error.0.starts_with("Certificate extension id-fido-gen-ce-aaguid"), "{error}");
}

#[tokio::test]
async fn refuses_what_simplewebauthn_refuses() {
    let challenges = Challenges::default();
    let mut authenticator = Authenticator::new(Algorithm::Es256, Attestation::None);

    // a challenge that was never issued, or was already used.
    let options = registration_options(RegistrationRequest {
        rp_name: "Imora",
        rp_id: RP_ID,
        user_id: USER_ID.as_bytes(),
        user_name: "a",
        user_display_name: "a",
        exclude_credentials: vec![ExistingCredential { id: base64url(b"x"), transports: Vec::new() }],
    });
    let response = authenticator.register(&options, ORIGIN);
    let error = verify_registration(&response, challenges.consume(), &origins(), RP_ID).await.unwrap_err();
    assert!(error.0.starts_with("Custom challenge verifier returned false"), "{error}");

    // another origin, then another relying party.
    challenges.issue(&options);
    let response = authenticator.register(&options, "https://evil.example.com");
    let error = verify_registration(&response, challenges.consume(), &origins(), RP_ID).await.unwrap_err();
    assert_eq!(
        error.0,
        "Unexpected registration response origin \"https://evil.example.com\", expected one of: https://photos.example.com"
    );
    challenges.issue(&options);
    let response = authenticator.register(&options, ORIGIN);
    let error = verify_registration(&response, challenges.consume(), &origins(), "example.com").await.unwrap_err();
    assert_eq!(error.0, "Unexpected RP ID hash");

    // a signature over other data, and a counter going back.
    let registered = register(&mut authenticator, &challenges).await.unwrap();
    let options = authentication_options(RP_ID);
    challenges.issue(&options);
    let mut response = authenticator.authenticate(&options, ORIGIN);
    response["response"]["signature"] = json!(base64url(&[0x30, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01]));
    let stored = StoredCredential { public_key: &registered.public_key, counter: 0 };
    let error = verify_authentication(&response, challenges.consume(), &origins(), RP_ID, stored).await.unwrap_err();
    assert_eq!(error.0, "Signature verification failed");

    authenticator.counts = true;
    assert_eq!(login(&mut authenticator, &challenges, &registered, 0).await, Ok(1));
    let error = login(&mut authenticator, &challenges, &registered, 5).await.unwrap_err();
    assert_eq!(error.0, "Response counter value 2 was lower than expected 5");
}

#[test]
fn verifies_rs256_keys() {
    let lines: Vec<&str> = include_str!("testdata/rs256.hex").lines().collect();
    let (n, signature) = (hex(lines[0]), hex(lines[1]));
    let key = ciborium::Value::Map(vec![
        (1.into(), 3.into()),
        (3.into(), (-257).into()),
        ((-1).into(), ciborium::Value::Bytes(n)),
        ((-2).into(), ciborium::Value::Bytes(vec![1, 0, 1])),
    ]);
    let mut bytes = Vec::new();
    ciborium::into_writer(&key, &mut bytes).unwrap();
    let key = cose::Key::decode(&bytes).unwrap();
    assert_eq!(key.verify(&signature, b"imora passkey", None), Ok(true));
    assert_eq!(key.verify(&signature, b"imora passkey!", None), Ok(false));
}

/// the p-256 scalar of `testdata/attestation.der`.
const ATTESTATION_KEY: [u8; 32] = [
    0x4a, 0x2f, 0x53, 0xb5, 0xf9, 0xc1, 0x86, 0x3e, 0x6e, 0xb1, 0x7a, 0x1f, 0xb8, 0x8a, 0xa8, 0x99, 0xac, 0x41, 0x4e,
    0x08, 0x29, 0x65, 0x81, 0xa5, 0x8c, 0x28, 0xd6, 0xcb, 0xd8, 0xaa, 0x5b, 0xa4,
];

fn hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

fn uuid_bytes(text: &str) -> Box<[u8; 16]> {
    Box::new(hex(&text.replace('-', "")).try_into().unwrap())
}

fn algorithm_id(algorithm: Algorithm) -> i64 {
    match algorithm {
        Algorithm::Es256 => -7,
        Algorithm::EdDsa => -8,
        Algorithm::MlDsa44 => -48,
    }
}
