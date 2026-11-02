use imora_webauthn::soft::{Algorithm, Attestation, Authenticator};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};

const APPLE_PASSWORDS: [u8; 16] =
    [0xfb, 0xfc, 0x30, 0x07, 0x15, 0x4e, 0x4e, 0xcc, 0x8c, 0x0b, 0x6e, 0x02, 0x05, 0x57, 0xd7, 0xbd];
const CHROME_ON_MACOS: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

struct Server {
    client: Client,
    base: String,
    origin: String,
}

impl Server {
    async fn call(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value, Vec<String>) {
        let mut request = self
            .client
            .request(method.clone(), format!("{}/api{path}", self.base))
            .header("origin", &self.origin)
            .header("user-agent", CHROME_ON_MACOS);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.expect("the server answers");
        let status = response.status();
        let cookies = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|value| value.to_str().ok().map(str::to_owned))
            .collect();
        let text = response.text().await.unwrap_or_default();
        let body = serde_json::from_str(&text).unwrap_or(Value::Null);
        println!("{method} {path} -> {} {}", status.as_u16(), text);
        (status, body, cookies)
    }
}

fn keys(value: &Value) -> Vec<&str> {
    value.as_object().map(|map| map.keys().map(String::as_str).collect()).unwrap_or_default()
}

/// the passkey routes over http with the software authenticator, against a running server at
/// `IMORA_PASSKEY_E2E_URL` with an admin's `IMORA_PASSKEY_E2E_EMAIL` and `IMORA_PASSKEY_E2E_PASSWORD`. the
/// same run passes against imora and immich 3.4.
#[tokio::test]
#[ignore = "needs a running server in IMORA_PASSKEY_E2E_URL"]
async fn passkeys_end_to_end() {
    let base = std::env::var("IMORA_PASSKEY_E2E_URL").expect("IMORA_PASSKEY_E2E_URL");
    let email = std::env::var("IMORA_PASSKEY_E2E_EMAIL").expect("IMORA_PASSKEY_E2E_EMAIL");
    let password = std::env::var("IMORA_PASSKEY_E2E_PASSWORD").expect("IMORA_PASSKEY_E2E_PASSWORD");
    let server = Server { client: Client::new(), origin: base.clone(), base };

    let (status, login, _) =
        server.call(Method::POST, "/auth/login", None, Some(json!({ "email": email, "password": password }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let token = login["accessToken"].as_str().unwrap().to_owned();
    let token = Some(token.as_str());

    let (_, version, _) = server.call(Method::GET, "/server/version", None, None).await;
    assert_eq!(version["featureLevel"], 2);
    let (_, public, _) = server.call(Method::GET, "/server/config", None, None).await;
    assert!(public.is_object());
    let (_, public, _) = server.call(Method::GET, "/public/config", None, None).await;
    assert_eq!(public["passkey"], json!({ "enabled": true }));

    // three passkeys: named after the authenticator model, after the browser, and by the user.
    let mut created = Vec::new();
    let mut authenticators = Vec::new();
    for (algorithm, attestation, aaguid, name) in [
        (Algorithm::Es256, Attestation::None, APPLE_PASSWORDS, None),
        (Algorithm::EdDsa, Attestation::PackedSelf, [0; 16], None),
        (Algorithm::MlDsa44, Attestation::None, [0; 16], Some("My key")),
    ] {
        let (status, options, _) = server.call(Method::POST, "/passkeys/registration/start", token, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            keys(&options),
            [
                "challenge",
                "rp",
                "user",
                "pubKeyCredParams",
                "timeout",
                "attestation",
                "excludeCredentials",
                "authenticatorSelection",
                "extensions",
                "hints"
            ]
        );
        let algs: Vec<i64> =
            options["pubKeyCredParams"].as_array().unwrap().iter().map(|p| p["alg"].as_i64().unwrap()).collect();
        assert_eq!(algs, [-48, -8, -7, -257]);
        assert_eq!(options["excludeCredentials"].as_array().unwrap().len(), created.len());

        let mut authenticator = Authenticator::new(algorithm, attestation);
        authenticator.aaguid = aaguid;
        let response = authenticator.register(&options, &server.origin);
        let mut body = json!({ "response": response });
        if let Some(name) = name {
            body["name"] = json!(name);
        }
        let (status, passkey, _) =
            server.call(Method::POST, "/passkeys/registration/finish", token, Some(body.clone())).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(keys(&passkey), ["id", "name", "createdAt", "updatedAt", "usedAt"]);
        assert_eq!(passkey["usedAt"], Value::Null);

        // the challenge is gone once used.
        let (status, error, _) = server.call(Method::POST, "/passkeys/registration/finish", token, Some(body)).await;
        assert_eq!((status, error), (StatusCode::BAD_REQUEST, json!({ "message": "Passkey registration failed" })));

        created.push(passkey);
        authenticators.push(authenticator);
    }
    assert_eq!(created[0]["name"], "Apple Passwords");
    assert_eq!(created[1]["name"], "Chrome on macOS");
    assert_eq!(created[2]["name"], "My key");

    let (_, options, _) = server.call(Method::POST, "/passkeys/registration/start", token, None).await;
    let response = authenticators[0].register_again(&options, &server.origin);
    let (status, error, _) =
        server.call(Method::POST, "/passkeys/registration/finish", token, Some(json!({ "response": response }))).await;
    assert_eq!((status, error), (StatusCode::BAD_REQUEST, json!({ "message": "Passkey is already registered" })));

    let (status, list, _) = server.call(Method::GET, "/passkeys", token, None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&Value> = list.as_array().unwrap().iter().map(|p| &p["id"]).collect();
    assert_eq!(ids, [&created[2]["id"], &created[1]["id"], &created[0]["id"]]);

    // a login with each passkey.
    for authenticator in &mut authenticators {
        let (status, options, _) = server.call(Method::POST, "/passkeys/authentication/start", None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(keys(&options), ["rpId", "challenge", "timeout", "userVerification"]);
        let response = authenticator.authenticate(&options, &server.origin);
        let body = json!({ "response": response });
        let (status, session, cookies) =
            server.call(Method::POST, "/passkeys/authentication/finish", None, Some(body.clone())).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(
            keys(&session),
            [
                "accessToken",
                "userId",
                "userEmail",
                "name",
                "isAdmin",
                "profileImagePath",
                "shouldChangePassword",
                "isOnboarded"
            ]
        );
        assert!(cookies.iter().any(|cookie| cookie.contains("_auth_type=passkey;")), "{cookies:?}");
        let (status, me, _) = server.call(Method::GET, "/users/me", session["accessToken"].as_str(), None).await;
        assert_eq!((status, &me["email"]), (StatusCode::OK, &json!(email)));

        let (status, error, _) = server.call(Method::POST, "/passkeys/authentication/finish", None, Some(body)).await;
        assert_eq!((status, error), (StatusCode::UNAUTHORIZED, json!({ "message": "Invalid passkey" })));
    }

    // another user's handle.
    let (_, options, _) = server.call(Method::POST, "/passkeys/authentication/start", None, None).await;
    let mut response = authenticators[0].authenticate(&options, &server.origin);
    response["response"]["userHandle"] = json!("YWJj");
    let (status, error, _) =
        server.call(Method::POST, "/passkeys/authentication/finish", None, Some(json!({ "response": response }))).await;
    assert_eq!((status, error), (StatusCode::UNAUTHORIZED, json!({ "message": "Invalid passkey" })));

    let id = created[0]["id"].as_str().unwrap();
    let (status, passkey, _) = server.call(Method::GET, &format!("/passkeys/{id}"), token, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(passkey["usedAt"].is_string());
    let (status, passkey, _) =
        server.call(Method::PATCH, &format!("/passkeys/{id}"), token, Some(json!({ "name": "Renamed" }))).await;
    assert_eq!((status, &passkey["name"]), (StatusCode::OK, &json!("Renamed")));
    let (status, passkey, _) =
        server.call(Method::PATCH, &format!("/passkeys/{id}"), token, Some(json!({ "name": null }))).await;
    assert_eq!((status, &passkey["name"]), (StatusCode::OK, &Value::Null));

    for passkey in &created {
        let path = format!("/passkeys/{}", passkey["id"].as_str().unwrap());
        let (status, _, _) = server.call(Method::DELETE, &path, token, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, error, _) = server.call(Method::GET, &path, token, None).await;
        assert_eq!(
            (status, error),
            (StatusCode::BAD_REQUEST, json!({ "message": "Not found or no passkey.read access" }))
        );
    }
}
