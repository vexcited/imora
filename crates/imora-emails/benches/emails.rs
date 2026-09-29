//! `imora-emails` against gallery's react email templates rendered by `@react-email/render`, see
//! `bench/js/emails.mjs`: the html and the plain text of one album invitation.

use imora_bench::Bench;
use imora_emails::{Template, render};

fn main() {
    let bench = Bench::new("imora-emails");
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let data: serde_json::Map<String, serde_json::Value> = serde_json::from_str(
        &std::fs::read_to_string(format!("{root}/bench/fixtures/email-album-invite.json")).expect("fixture"),
    )
    .expect("json");
    let data: Vec<(&str, Option<&str>)> = data.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let rendered = render(&Template::AlbumInvite, &data, "").expect("renders");
    let html = std::fs::read_to_string(format!("{root}/bench/fixtures/email-album-invite.html")).expect("fixture");
    assert_eq!(rendered.html, html, "the same html as gallery");
    bench.run("album invite, html and text", || render(&Template::AlbumInvite, &data, "").map(|r| r.text.len()));
    let custom = "<p>Hi {recipientName}, {senderName} shared <b>{albumName}</b> with you.</p>";
    bench.run("album invite with a custom template", || {
        render(&Template::AlbumInvite, &data, custom).map(|r| r.text.len())
    });
}
