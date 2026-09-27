//! gallery's `EmailRepository` transport: nodemailer's smtp settings, `verify` and `sendMail`.

use std::time::Duration;

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    address::Envelope,
    message::{
        Attachment, Mailbox, MultiPart, SinglePart,
        header::{ContentType, HeaderName, HeaderValue},
    },
    transport::smtp::{
        authentication::Credentials,
        client::{Tls, TlsParameters},
    },
};
use serde_json::Value;

/// `createTransport`: tls checks follow `ignoreCert`, `secure` connects over tls from the start, and
/// credentials are used when either is set. nodemailer gives up connecting after five seconds.
fn transport(options: &Value) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
    let host = options["host"].as_str().unwrap_or_default();
    let tls = TlsParameters::builder(host.to_string())
        .dangerous_accept_invalid_certs(options["ignoreCert"] == true)
        .build()
        .map_err(|e| e.to_string())?;
    let secure = options["secure"] == true;
    let port = options["port"].as_u64().map(|p| p as u16).unwrap_or(if secure { 465 } else { 587 });
    let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
        .port(port)
        .timeout(Some(Duration::from_secs(5)))
        .tls(if secure { Tls::Wrapper(tls) } else { Tls::Opportunistic(tls) });
    let username = options["username"].as_str().unwrap_or_default();
    let password = options["password"].as_str().unwrap_or_default();
    if !username.is_empty() || !password.is_empty() {
        builder = builder.credentials(Credentials::new(username.into(), password.into()));
    }
    Ok(builder.build())
}

/// nodemailer's `verify`: connect, greet and log in when credentials are set.
pub async fn verify(options: &Value) -> Result<(), String> {
    match transport(options)?.test_connection().await {
        Ok(true) => Ok(()),
        Ok(false) => Err("connection refused".into()),
        Err(error) => Err(error.to_string()),
    }
}

/// an image shown inline through `cid:<cid>`, gallery attaches the album thumbnail this way.
pub struct InlineImage {
    pub filename: String,
    pub cid: String,
    pub path: String,
}

pub struct Mail<'a> {
    pub from: &'a str,
    pub to: &'a str,
    pub subject: &'a str,
    pub html: &'a str,
    pub text: &'a str,
    pub images: &'a [InlineImage],
}

/// nodemailer's `_encodeAddressName`: word characters and spaces stay bare, other printable ascii is
/// quoted, anything else becomes an encoded word.
fn address(mailbox: &Mailbox) -> String {
    let Some(name) = mailbox.name.as_deref().filter(|n| !n.is_empty()) else { return mailbox.email.to_string() };
    let bare = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ' ');
    if bare {
        format!("{name} <{}>", mailbox.email)
    } else if name.chars().all(|c| (' '..='~').contains(&c)) {
        format!("\"{}\" <{}>", name.replace('\\', "\\\\").replace('"', "\\\""), mailbox.email)
    } else {
        mailbox.to_string()
    }
}

/// `sendMail`, answered with the message id. gallery does not pass `replyTo` on, so neither does imora.
pub async fn send(options: &Value, mail: Mail<'_>) -> Result<String, String> {
    let from: Mailbox = mail.from.parse().map_err(|e| format!("invalid from address: {e}"))?;
    let to: Mailbox = mail.to.parse().map_err(|e| format!("invalid recipient: {e}"))?;
    // nodemailer's message ids read `<uuid@sender domain>`.
    let domain = from.email.domain().to_string();
    let message_id = format!("<{}@{domain}>", uuid::Uuid::new_v4());

    // nodemailer nests the html in a related part only when images go with it.
    let alternative = MultiPart::alternative().singlepart(SinglePart::plain(mail.text.to_string()));
    let body = if mail.images.is_empty() {
        alternative.singlepart(SinglePart::html(mail.html.to_string()))
    } else {
        let mut html = MultiPart::related().singlepart(SinglePart::html(mail.html.to_string()));
        for image in mail.images {
            let body = tokio::fs::read(&image.path).await.map_err(|e| format!("unable to read {}: {e}", image.path))?;
            let kind = ContentType::parse(crate::media::lookup(&image.filename)).unwrap_or(ContentType::TEXT_PLAIN);
            html = html.singlepart(Attachment::new_inline(image.cid.clone()).body(body, kind));
        }
        alternative.multipart(html)
    };
    let envelope = Envelope::new(Some(from.email.clone()), vec![to.email.clone()]).map_err(|e| e.to_string())?;
    let header = |name: &'static str, value: String| HeaderValue::new(HeaderName::new_from_ascii_str(name), value);
    let message = Message::builder()
        .message_id(Some(message_id.clone()))
        .raw_header(header("From", address(&from)))
        .raw_header(header("To", address(&to)))
        .envelope(envelope)
        .subject(mail.subject)
        .multipart(body)
        .map_err(|e| e.to_string())?;
    transport(options)?.send(message).await.map_err(|e| e.to_string())?;
    Ok(message_id)
}
