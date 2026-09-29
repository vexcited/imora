//! `imora-html-to-text` against html-to-text 9.0.5 through `@react-email/render`'s `toPlainText`,
//! see `bench/js/html-to-text.mjs`.

use imora_bench::Bench;

fn main() {
    let bench = Bench::new("imora-html-to-text");
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let email = std::fs::read_to_string(format!("{root}/bench/fixtures/email-album-invite.html")).expect("fixture");
    let expected = std::fs::read_to_string(format!("{root}/bench/fixtures/email-album-invite.txt")).expect("fixture");
    assert_eq!(imora_html_to_text::html_to_text(&email).expect("converts"), expected, "the same text as gallery");
    bench.run("album invite email (8.5 KB)", || imora_html_to_text::html_to_text(&email));

    let cases: Vec<serde_json::Value> = serde_json::from_str(
        &std::fs::read_to_string(format!("{root}/crates/imora-html-to-text/tests/html_to_text.json")).expect("fixture"),
    )
    .expect("json");
    let documents: Vec<String> =
        cases.iter().filter(|c| c["text"].is_string()).filter_map(|c| c["html"].as_str().map(str::to_owned)).collect();
    bench.run(&format!("{} parity documents", documents.len()), || {
        documents.iter().map(|d| imora_html_to_text::html_to_text(d).map_or(0, |t| t.len())).sum::<usize>()
    });
}
