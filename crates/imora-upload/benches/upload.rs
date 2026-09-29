//! the multipart parser every upload goes through, against busboy 1.6.0 that gallery's multer
//! uses, see `bench/js/upload.mjs`. the body is what the web app sends: four form fields and the
//! 20 mp photo, fed in the 64 KiB chunks node's http stream hands out.

use imora_bench::Bench;
use imora_upload::busboy::{Event, Multipart, parse_content_type};

const BOUNDARY: &str = "----ImoraBenchBoundary7MA4YWxkTrZu0gW";

fn body(photo: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(photo.len() + 1024);
    for (name, value) in [
        ("deviceAssetId", "photo.jpg-8261312"),
        ("deviceId", "WEB"),
        ("fileCreatedAt", "2024-06-01T12:00:00.000Z"),
        ("fileModifiedAt", "2024-06-01T12:00:00.000Z"),
    ] {
        body.extend_from_slice(
            format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes(),
        );
    }
    body.extend_from_slice(
        format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"assetData\"; filename=\"photo.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(photo);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    body
}

fn main() {
    let bench = Bench::new("imora-upload");
    let photo = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bench/fixtures/cache/photo.jpg"))
        .expect("run bench/fixtures/fetch.sh");
    let body = body(&photo);
    let content_type = parse_content_type(&format!("multipart/form-data; boundary={BOUNDARY}")).expect("content type");
    bench.run("parse an 8 MB photo upload in 64 KiB chunks", || {
        let mut parser = Multipart::new(&content_type).expect("boundary");
        let mut bytes = 0;
        let mut fields = 0;
        for chunk in body.chunks(64 * 1024) {
            for event in parser.write(chunk) {
                match event {
                    Event::Data(data) => bytes += data.len(),
                    Event::Field { .. } => fields += 1,
                    _ => {}
                }
            }
        }
        parser.finish();
        assert_eq!((bytes, fields), (photo.len(), 4));
        bytes
    });
}
