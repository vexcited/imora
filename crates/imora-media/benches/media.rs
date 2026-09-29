//! `imora-media` against gallery's sharp 0.35.3, thumbhash 0.1.1 and exiftool-vendored 35.21.0,
//! see `bench/js/media.mjs`. `bench/fixtures/fetch.sh` downloads the photo. `IMORA_LIBVIPS`
//! picks the libvips imora loads, sharp's own bundled build for a like for like comparison.

use std::path::{Path, PathBuf};

use imora_bench::Bench;
use imora_media::sharp::{self, Colorspace, Format, Input, Options};

/// `AssetGenerateThumbnails` for a photo with gallery's default image settings: the original
/// decoded once to cover 1440, then the 250 webp thumbnail, the 1440 jpeg preview and the
/// thumbhash from those pixels, through the job's own `sharp::generate`.
fn thumbnails(photo: &Path, out: &Path) -> Vec<u8> {
    let base = Options { colorspace: Some(Colorspace::P3), ..Options::default() };
    let raw = sharp::decode(Input::File(photo), &Options { size: Some(1440), ..base.clone() }).expect("decode");
    let (thumbnail, preview) = (out.join("thumbnail.webp"), out.join("preview.jpeg"));
    let outputs = [
        sharp::Output {
            options: Options { size: Some(250), ..base.clone() },
            format: Format::Webp,
            quality: 80,
            progressive: false,
            path: &thumbnail,
        },
        sharp::Output {
            options: Options { size: Some(1440), ..base.clone() },
            format: Format::Jpeg,
            quality: 80,
            progressive: false,
            path: &preview,
        },
    ];
    sharp::generate(&raw, &base, &outputs).expect("generate")
}

fn main() {
    let bench = Bench::new("imora-media");
    let root = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let photo = root.join("bench/fixtures/cache/photo.jpg");
    assert!(photo.exists(), "run bench/fixtures/fetch.sh first");
    let out = std::env::temp_dir().join("imora-bench-media");
    std::fs::create_dir_all(&out).expect("out dir");

    bench.run("thumbnails of a 20 MP jpeg", || thumbnails(&photo, &out));
    bench.run("decode a 20 MP jpeg to 1440 px", || {
        sharp::decode(
            Input::File(&photo),
            &Options { size: Some(1440), colorspace: Some(Colorspace::P3), ..Options::default() },
        )
        .expect("decode")
        .data
        .len()
    });

    if std::env::var("BENCH_STEPS").is_ok() {
        let base = Options { colorspace: Some(Colorspace::P3), ..Options::default() };
        let raw = sharp::decode(Input::File(&photo), &Options { size: Some(1440), ..base.clone() }).expect("decode");
        let path = out.join("step");
        bench.run("step: thumbhash", || sharp::thumbhash(Input::Raw(&raw), &base).expect("hash"));
        bench.run("step: 250 webp", || {
            sharp::thumbnail(
                Input::Raw(&raw),
                &Options { size: Some(250), ..base.clone() },
                Format::Webp,
                80,
                false,
                &path,
            )
        });
        bench.run("step: 1440 jpeg", || {
            sharp::thumbnail(
                Input::Raw(&raw),
                &Options { size: Some(1440), ..base.clone() },
                Format::Jpeg,
                80,
                false,
                &path,
            )
        });
    }

    // the pixels `bench/js/media.mjs` hashes, written by it.
    let cache = root.join("bench/fixtures/cache");
    if let Some(entry) =
        std::fs::read_dir(&cache).expect("cache").flatten().find(|e| e.file_name().to_string_lossy().ends_with(".rgba"))
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        let dims = name.trim_start_matches("thumbhash-").trim_end_matches(".rgba");
        let (w, h) = dims
            .split_once('x')
            .map(|(w, h)| (w.parse::<usize>().expect("w"), h.parse::<usize>().expect("h")))
            .expect("dims");
        let rgba = std::fs::read(entry.path()).expect("rgba");
        let expected = std::fs::read_to_string(cache.join(format!("thumbhash-{w}x{h}.hex"))).expect("hex");
        let hash: String =
            imora_media::thumbhash::rgba_to_thumb_hash(w, h, &rgba).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hash, expected.trim(), "the same thumbhash as the package");
        bench.run(&format!("thumbhash of {w}x{h} rgba"), || imora_media::thumbhash::rgba_to_thumb_hash(w, h, &rgba));
    }

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
    bench.run_async(&runtime, "read the exif of a photo", || imora_media::exif::read::read_tags(&photo, false));
}
