//! libvips, loaded at runtime so the binary builds without it: the handful of operations gallery's
//! sharp pipeline runs. `IMORA_LIBVIPS` points at the library when it is not in a usual place.

use std::{
    ffi::{CStr, CString, c_char, c_double, c_int, c_void},
    path::Path,
    ptr,
    sync::OnceLock,
};

use libloading::Library;

type VImage = c_void;
type Out = *mut *mut VImage;
const END: *const c_char = ptr::null();

pub const ANGLE_D0: c_int = 0;
pub const ANGLE_D90: c_int = 1;
pub const ANGLE_D180: c_int = 2;
pub const ANGLE_D270: c_int = 3;
pub const DIRECTION_HORIZONTAL: c_int = 0;
pub const DIRECTION_VERTICAL: c_int = 1;
pub const FORMAT_UCHAR: c_int = 0;
pub const FORMAT_USHORT: c_int = 2;
pub const INTERPRETATION_B_W: c_int = 1;
pub const INTERPRETATION_LABS: c_int = 21;
pub const INTERPRETATION_SRGB: c_int = 22;
pub const INTERPRETATION_RGB16: c_int = 25;
pub const INTERPRETATION_GREY16: c_int = 26;
pub const INTERPRETATION_SCRGB: c_int = 28;
const INTENT_PERCEPTUAL: c_int = 0;
const KERNEL_LANCZOS3: c_int = 5;
const FAIL_ON_NONE: c_int = 0;
const FAIL_ON_ERROR: c_int = 2;
const SUBSAMPLE_ON: c_int = 1;
const SUBSAMPLE_OFF: c_int = 2;
const KEEP_ICC: c_int = 1 << 3;
const TYPE_BLOB_NAME: &CStr = c"VipsBlob";

struct Api {
    _lib: Library,
    error_buffer: unsafe extern "C" fn() -> *const c_char,
    error_clear: unsafe extern "C" fn(),
    new_from_file: unsafe extern "C" fn(*const c_char, ...) -> *mut VImage,
    new_from_buffer: unsafe extern "C" fn(*const c_void, usize, *const c_char, ...) -> *mut VImage,
    new_from_memory_copy: unsafe extern "C" fn(*const c_void, usize, c_int, c_int, c_int, c_int) -> *mut VImage,
    new_matrix: unsafe extern "C" fn(c_int, c_int) -> *mut VImage,
    new_from_image: unsafe extern "C" fn(*mut VImage, *const c_double, c_int) -> *mut VImage,
    getpoint: unsafe extern "C" fn(*mut VImage, *mut *mut c_double, *mut c_int, c_int, c_int, ...) -> c_int,
    write_to_memory: unsafe extern "C" fn(*mut VImage, *mut usize) -> *mut c_void,
    g_free: unsafe extern "C" fn(*mut c_void),
    unref: unsafe extern "C" fn(*mut c_void),
    width: unsafe extern "C" fn(*const VImage) -> c_int,
    height: unsafe extern "C" fn(*const VImage) -> c_int,
    bands: unsafe extern "C" fn(*const VImage) -> c_int,
    format: unsafe extern "C" fn(*const VImage) -> c_int,
    interpretation: unsafe extern "C" fn(*const VImage) -> c_int,
    has_alpha: unsafe extern "C" fn(*mut VImage) -> c_int,
    get_typeof: unsafe extern "C" fn(*const VImage, *const c_char) -> usize,
    get_int: unsafe extern "C" fn(*const VImage, *const c_char, *mut c_int) -> c_int,
    remove: unsafe extern "C" fn(*mut VImage, *const c_char) -> c_int,
    type_from_name: unsafe extern "C" fn(*const c_char) -> usize,
    copy: unsafe extern "C" fn(*mut VImage, Out, ...) -> c_int,
    rot: unsafe extern "C" fn(*mut VImage, Out, c_int, ...) -> c_int,
    flip: unsafe extern "C" fn(*mut VImage, Out, c_int, ...) -> c_int,
    affine: unsafe extern "C" fn(*mut VImage, Out, c_double, c_double, c_double, c_double, ...) -> c_int,
    interpolate_new: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    array_double_new: unsafe extern "C" fn(*const c_double, c_int) -> *mut c_void,
    area_unref: unsafe extern "C" fn(*mut c_void),
    cast: unsafe extern "C" fn(*mut VImage, Out, c_int, ...) -> c_int,
    colourspace: unsafe extern "C" fn(*mut VImage, Out, c_int, ...) -> c_int,
    icc_transform: unsafe extern "C" fn(*mut VImage, Out, *const c_char, ...) -> c_int,
    resize: unsafe extern "C" fn(*mut VImage, Out, c_double, ...) -> c_int,
    premultiply: unsafe extern "C" fn(*mut VImage, Out, ...) -> c_int,
    unpremultiply: unsafe extern "C" fn(*mut VImage, Out, ...) -> c_int,
    extract_area: unsafe extern "C" fn(*mut VImage, Out, c_int, c_int, c_int, c_int, ...) -> c_int,
    bandjoin_const1: unsafe extern "C" fn(*mut VImage, Out, c_double, ...) -> c_int,
    flatten: unsafe extern "C" fn(*mut VImage, Out, ...) -> c_int,
    extract_band: unsafe extern "C" fn(*mut VImage, Out, c_int, ...) -> c_int,
    foreign_find_load: unsafe extern "C" fn(*const c_char) -> *const c_char,
    jpegsave: unsafe extern "C" fn(*mut VImage, *const c_char, ...) -> c_int,
    webpsave: unsafe extern "C" fn(*mut VImage, *const c_char, ...) -> c_int,
    /// missing before libvips 8.11.
    jxlsave: Option<unsafe extern "C" fn(*mut VImage, *const c_char, ...) -> c_int>,
    version: unsafe extern "C" fn(c_int) -> c_int,
}

// libvips is thread safe, and every image pointer here is owned by one [`Image`].
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

fn candidates() -> Vec<String> {
    let mut list = Vec::new();
    if let Ok(path) = std::env::var("IMORA_LIBVIPS") {
        list.push(path);
    }
    list.extend(
        [
            "libvips.so.42",
            "/usr/local/lib/libvips.so.42",
            "libvips.42.dylib",
            "/opt/homebrew/lib/libvips.42.dylib",
            "/usr/local/lib/libvips.42.dylib",
        ]
        .map(String::from),
    );
    list
}

fn load() -> Result<Api, String> {
    let mut errors = Vec::new();
    for candidate in candidates() {
        match unsafe { Library::new(&candidate) } {
            Ok(lib) => return bind(lib).map_err(|error| format!("{candidate}: {error}")),
            Err(error) => errors.push(format!("{candidate}: {error}")),
        }
    }
    Err(format!("libvips could not be loaded ({})", errors.join("; ")))
}

fn bind(lib: Library) -> Result<Api, libloading::Error> {
    macro_rules! sym {
        ($name:literal) => {
            *unsafe { lib.get(concat!($name, "\0").as_bytes())? }
        };
    }
    let init: unsafe extern "C" fn(*const c_char) -> c_int = sym!("vips_init");
    unsafe { init(c"imora".as_ptr()) };
    // sharp's `sharp.cache({ files: 0 })`: never keep input files open between jobs.
    let cache_set_max_files: unsafe extern "C" fn(c_int) = sym!("vips_cache_set_max_files");
    unsafe { cache_set_max_files(0) };
    // `IMORA_VIPS_OPERATION_CACHE=0`, sharp's `sharp.cache(false)`: benchmarks repeat one input, which
    // the operation cache would answer from memory where a job never sees the same photo twice.
    if std::env::var("IMORA_VIPS_OPERATION_CACHE").as_deref() == Ok("0") {
        let cache_set_max: unsafe extern "C" fn(c_int) = sym!("vips_cache_set_max");
        unsafe { cache_set_max(0) };
    }
    Ok(Api {
        error_buffer: sym!("vips_error_buffer"),
        error_clear: sym!("vips_error_clear"),
        new_from_file: sym!("vips_image_new_from_file"),
        new_from_buffer: sym!("vips_image_new_from_buffer"),
        new_from_memory_copy: sym!("vips_image_new_from_memory_copy"),
        new_matrix: sym!("vips_image_new_matrix"),
        new_from_image: sym!("vips_image_new_from_image"),
        getpoint: sym!("vips_getpoint"),
        write_to_memory: sym!("vips_image_write_to_memory"),
        g_free: sym!("g_free"),
        unref: sym!("g_object_unref"),
        width: sym!("vips_image_get_width"),
        height: sym!("vips_image_get_height"),
        bands: sym!("vips_image_get_bands"),
        format: sym!("vips_image_get_format"),
        interpretation: sym!("vips_image_get_interpretation"),
        has_alpha: sym!("vips_image_hasalpha"),
        get_typeof: sym!("vips_image_get_typeof"),
        get_int: sym!("vips_image_get_int"),
        version: sym!("vips_version"),
        remove: sym!("vips_image_remove"),
        type_from_name: sym!("g_type_from_name"),
        copy: sym!("vips_copy"),
        rot: sym!("vips_rot"),
        affine: sym!("vips_affine"),
        interpolate_new: sym!("vips_interpolate_new"),
        array_double_new: sym!("vips_array_double_new"),
        area_unref: sym!("vips_area_unref"),
        flip: sym!("vips_flip"),
        cast: sym!("vips_cast"),
        colourspace: sym!("vips_colourspace"),
        icc_transform: sym!("vips_icc_transform"),
        resize: sym!("vips_resize"),
        premultiply: sym!("vips_premultiply"),
        unpremultiply: sym!("vips_unpremultiply"),
        extract_area: sym!("vips_extract_area"),
        bandjoin_const1: sym!("vips_bandjoin_const1"),
        flatten: sym!("vips_flatten"),
        extract_band: sym!("vips_extract_band"),
        foreign_find_load: sym!("vips_foreign_find_load"),
        jpegsave: sym!("vips_jpegsave"),
        webpsave: sym!("vips_webpsave"),
        jxlsave: unsafe { lib.get(b"vips_jxlsave\0") }.ok().map(|symbol| *symbol),
        _lib: lib,
    })
}

fn api() -> anyhow::Result<&'static Api> {
    API.get_or_init(load).as_ref().map_err(|error| anyhow::anyhow!("{error}"))
}

/// the loaded libvips' version, `major.minor.micro` like sharp's `versions.vips`.
pub fn version() -> Option<String> {
    let api = api().ok()?;
    let part = |n| unsafe { (api.version)(n) };
    Some(format!("{}.{}.{}", part(0), part(1), part(2)))
}

/// whether libvips could be loaded, for startup checks.
pub fn available() -> Result<(), String> {
    api().map(|_| ()).map_err(|error| error.to_string())
}

fn error(api: &Api, what: &str) -> anyhow::Error {
    let message = unsafe { CStr::from_ptr((api.error_buffer)()) }.to_string_lossy().trim().to_owned();
    unsafe { (api.error_clear)() };
    anyhow::anyhow!("{what}: {message}")
}

/// an owned `VipsImage`.
pub struct Image {
    ptr: *mut VImage,
}

unsafe impl Send for Image {}

impl Drop for Image {
    fn drop(&mut self) {
        if let Ok(api) = api() {
            unsafe { (api.unref)(self.ptr) };
        }
    }
}

fn wrap(api: &Api, ptr: *mut VImage, what: &str) -> anyhow::Result<Image> {
    if ptr.is_null() { Err(error(api, what)) } else { Ok(Image { ptr }) }
}

fn output(api: &Api, status: c_int, out: *mut VImage, what: &str) -> anyhow::Result<Image> {
    if status != 0 { Err(error(api, what)) } else { wrap(api, out, what) }
}

fn cstring(text: &str) -> anyhow::Result<CString> {
    CString::new(text).map_err(|_| anyhow::anyhow!("nul byte in {text:?}"))
}

impl Image {
    /// `sharp(path, { failOn })`, with sharp's unlimited input options.
    pub fn open(path: &Path, fail_on_error: bool) -> anyhow::Result<Self> {
        let api = api()?;
        let name = cstring(&path.to_string_lossy())?;
        let fail = if fail_on_error { FAIL_ON_ERROR } else { FAIL_ON_NONE };
        let ptr = unsafe { (api.new_from_file)(name.as_ptr(), c"fail_on".as_ptr(), fail, END) };
        wrap(api, ptr, "open")
    }

    pub fn from_buffer(buffer: &[u8], fail_on_error: bool) -> anyhow::Result<Self> {
        let api = api()?;
        let fail = if fail_on_error { FAIL_ON_ERROR } else { FAIL_ON_NONE };
        let ptr = unsafe {
            (api.new_from_buffer)(buffer.as_ptr().cast(), buffer.len(), c"".as_ptr(), c"fail_on".as_ptr(), fail, END)
        };
        wrap(api, ptr, "open buffer")
    }

    /// the loader libvips picks for a file, like `VipsForeignLoadJpegFile`.
    pub fn loader(path: &Path) -> Option<String> {
        let api = api().ok()?;
        let name = cstring(&path.to_string_lossy()).ok()?;
        let loader = unsafe { (api.foreign_find_load)(name.as_ptr()) };
        if loader.is_null() {
            unsafe { (api.error_clear)() };
            return None;
        }
        Some(unsafe { CStr::from_ptr(loader) }.to_string_lossy().into_owned())
    }

    /// `jpegload(path, { shrink })`, sharp's jpeg shrink on load.
    pub fn open_jpeg_shrink(path: &Path, fail_on_error: bool, shrink: c_int) -> anyhow::Result<Self> {
        let api = api()?;
        let name = cstring(&path.to_string_lossy())?;
        let fail = if fail_on_error { FAIL_ON_ERROR } else { FAIL_ON_NONE };
        let ptr =
            unsafe { (api.new_from_file)(name.as_ptr(), c"fail_on".as_ptr(), fail, c"shrink".as_ptr(), shrink, END) };
        wrap(api, ptr, "open")
    }

    /// `webpload(path, { scale })`, sharp's webp shrink on load.
    pub fn open_webp_scale(path: &Path, fail_on_error: bool, scale: f64) -> anyhow::Result<Self> {
        let api = api()?;
        let name = cstring(&path.to_string_lossy())?;
        let fail = if fail_on_error { FAIL_ON_ERROR } else { FAIL_ON_NONE };
        let ptr = unsafe {
            (api.new_from_file)(name.as_ptr(), c"fail_on".as_ptr(), fail, c"scale".as_ptr(), scale as c_double, END)
        };
        wrap(api, ptr, "open")
    }

    /// raw 8-bit pixels, interpreted as sRGB for 3 or more bands like sharp's raw input.
    pub fn from_raw(data: &[u8], width: i32, height: i32, channels: i32) -> anyhow::Result<Self> {
        let api = api()?;
        let ptr = unsafe {
            (api.new_from_memory_copy)(data.as_ptr().cast(), data.len(), width, height, channels, FORMAT_UCHAR)
        };
        wrap(api, ptr, "open raw")?.raw_interpretation()
    }

    /// the interpretation sharp gives raw pixels: sRGB for 3 or more bands, else black and white.
    pub fn raw_interpretation(&self) -> anyhow::Result<Self> {
        let api = api()?;
        let interpretation = if self.bands() < 3 { INTERPRETATION_B_W } else { INTERPRETATION_SRGB };
        let mut out = ptr::null_mut();
        let status = unsafe { (api.copy)(self.ptr, &mut out, c"interpretation".as_ptr(), interpretation, END) };
        output(api, status, out, "raw interpretation")
    }

    pub fn width(&self) -> i32 {
        api().map_or(0, |api| unsafe { (api.width)(self.ptr) })
    }

    pub fn height(&self) -> i32 {
        api().map_or(0, |api| unsafe { (api.height)(self.ptr) })
    }

    pub fn bands(&self) -> i32 {
        api().map_or(0, |api| unsafe { (api.bands)(self.ptr) })
    }

    pub fn format(&self) -> i32 {
        api().map_or(0, |api| unsafe { (api.format)(self.ptr) })
    }

    pub fn interpretation(&self) -> i32 {
        api().map_or(0, |api| unsafe { (api.interpretation)(self.ptr) })
    }

    pub fn has_alpha(&self) -> bool {
        api().is_ok_and(|api| unsafe { (api.has_alpha)(self.ptr) } != 0)
    }

    pub fn has_icc(&self) -> bool {
        let Ok(api) = api() else {
            return false;
        };
        let blob = unsafe { (api.type_from_name)(TYPE_BLOB_NAME.as_ptr()) };
        unsafe { (api.get_typeof)(self.ptr, c"icc-profile-data".as_ptr()) == blob }
    }

    pub fn int(&self, name: &str) -> Option<i32> {
        let api = api().ok()?;
        let name = cstring(name).ok()?;
        if unsafe { (api.get_typeof)(self.ptr, name.as_ptr()) } == 0 {
            return None;
        }
        let mut value = 0;
        (unsafe { (api.get_int)(self.ptr, name.as_ptr(), &mut value) } == 0).then_some(value)
    }

    /// a copy without these metadata fields.
    pub fn without(&self, names: &[&str]) -> anyhow::Result<Self> {
        let api = api()?;
        let mut out = ptr::null_mut();
        let status = unsafe { (api.copy)(self.ptr, &mut out, END) };
        let copy = output(api, status, out, "copy")?;
        for name in names {
            let name = cstring(name)?;
            unsafe { (api.remove)(copy.ptr, name.as_ptr()) };
        }
        Ok(copy)
    }

    pub fn rot(&self, angle: c_int) -> anyhow::Result<Self> {
        let api = api()?;
        let mut out = ptr::null_mut();
        let status = unsafe { (api.rot)(self.ptr, &mut out, angle, END) };
        output(api, status, out, "rot")
    }

    /// sharp's `affine(matrix)`: bilinear, on the default black and opaque background that
    /// `ApplyAlpha` puts in the image's colourspace, premultiplied when the pipeline is.
    pub fn affine(&self, matrix: [f64; 4], premultiplied: bool) -> anyhow::Result<Self> {
        let api = api()?;
        let background = self.background(premultiplied)?;
        let array = unsafe { (api.array_double_new)(background.as_ptr(), background.len() as c_int) };
        let interpolate = unsafe { (api.interpolate_new)(c"bilinear".as_ptr()) };
        let mut out = ptr::null_mut();
        let status = unsafe {
            (api.affine)(
                self.ptr,
                &mut out,
                matrix[0],
                matrix[1],
                matrix[2],
                matrix[3],
                c"interpolate".as_ptr(),
                interpolate,
                c"background".as_ptr(),
                array,
                END,
            )
        };
        unsafe { (api.unref)(interpolate) };
        unsafe { (api.area_unref)(array) };
        output(api, status, out, "affine")
    }

    /// `ApplyAlpha` of black and opaque: 16-bit scaled up, then `GetRgbaAsColourspace`'s one pixel
    /// image moved from srgb to the image's colourspace.
    fn background(&self, premultiplied: bool) -> anyhow::Result<Vec<f64>> {
        let api = api()?;
        let multiplier =
            if matches!(self.interpretation(), INTERPRETATION_RGB16 | INTERPRETATION_GREY16) { 256.0 } else { 1.0 };
        let mut colour = vec![0.0; if self.bands() > 2 { 3 } else { 1 }];
        if self.has_alpha() {
            let extra = if self.bands() > 4 { self.bands() - 3 } else { 1 };
            colour.extend(std::iter::repeat_n(255.0 * multiplier, extra as usize));
        }
        if colour.len() < 3 {
            return Ok(colour);
        }
        let matrix = wrap(api, unsafe { (api.new_matrix)(1, 1) }, "new_matrix")?;
        let pixel = unsafe { (api.new_from_image)(matrix.ptr, colour.as_ptr(), colour.len() as c_int) };
        let pixel = wrap(api, pixel, "new_from_image")?;
        let mut out = ptr::null_mut();
        let status = unsafe {
            (api.colourspace)(
                pixel.ptr,
                &mut out,
                self.interpretation(),
                c"source_space".as_ptr(),
                INTERPRETATION_SRGB,
                END,
            )
        };
        let mut pixel = output(api, status, out, "colourspace")?;
        if premultiplied {
            pixel = pixel.premultiply()?;
        }
        let mut vector = ptr::null_mut();
        let mut n = 0;
        if unsafe { (api.getpoint)(pixel.ptr, &mut vector, &mut n, 0, 0, END) } != 0 {
            return Err(error(api, "getpoint"));
        }
        let values = unsafe { std::slice::from_raw_parts(vector, n as usize) }.to_vec();
        unsafe { (api.g_free)(vector.cast()) };
        Ok(values)
    }

    pub fn flip(&self, direction: c_int) -> anyhow::Result<Self> {
        let api = api()?;
        let mut out = ptr::null_mut();
        let status = unsafe { (api.flip)(self.ptr, &mut out, direction, END) };
        output(api, status, out, "flip")
    }

    pub fn cast(&self, format: c_int) -> anyhow::Result<Self> {
        let api = api()?;
        let mut out = ptr::null_mut();
        let status = unsafe { (api.cast)(self.ptr, &mut out, format, END) };
        output(api, status, out, "cast")
    }

    /// `colourspace(space, { source_space })`.
    pub fn colourspace(&self, space: c_int) -> anyhow::Result<Self> {
        let api = api()?;
        let source = self.interpretation();
        let mut out = ptr::null_mut();
        let status = unsafe { (api.colourspace)(self.ptr, &mut out, space, c"source_space".as_ptr(), source, END) };
        output(api, status, out, "colourspace")
    }

    /// `icc_transform(profile, { input_profile?, embedded: true, depth, intent: perceptual })`.
    pub fn icc_transform(&self, profile: &str, input_profile: Option<&str>, depth: c_int) -> anyhow::Result<Self> {
        let api = api()?;
        let profile = cstring(profile)?;
        let mut out = ptr::null_mut();
        let status = match input_profile {
            Some(input) => {
                let input = cstring(input)?;
                unsafe {
                    (api.icc_transform)(
                        self.ptr,
                        &mut out,
                        profile.as_ptr(),
                        c"input_profile".as_ptr(),
                        input.as_ptr(),
                        c"embedded".as_ptr(),
                        1 as c_int,
                        c"depth".as_ptr(),
                        depth,
                        c"intent".as_ptr(),
                        INTENT_PERCEPTUAL,
                        END,
                    )
                }
            }
            None => unsafe {
                (api.icc_transform)(
                    self.ptr,
                    &mut out,
                    profile.as_ptr(),
                    c"embedded".as_ptr(),
                    1 as c_int,
                    c"depth".as_ptr(),
                    depth,
                    c"intent".as_ptr(),
                    INTENT_PERCEPTUAL,
                    END,
                )
            },
        };
        output(api, status, out, "icc_transform")
    }

    /// `resize(1 / hshrink, { vscale: 1 / vshrink, kernel: lanczos3 })`.
    pub fn resize(&self, hscale: f64, vscale: f64) -> anyhow::Result<Self> {
        let api = api()?;
        let mut out = ptr::null_mut();
        let status = unsafe {
            (api.resize)(
                self.ptr,
                &mut out,
                hscale,
                c"vscale".as_ptr(),
                vscale,
                c"kernel".as_ptr(),
                KERNEL_LANCZOS3,
                END,
            )
        };
        output(api, status, out, "resize")
    }

    pub fn premultiply(&self) -> anyhow::Result<Self> {
        let api = api()?;
        let mut out = ptr::null_mut();
        let status = unsafe { (api.premultiply)(self.ptr, &mut out, END) };
        output(api, status, out, "premultiply")
    }

    pub fn unpremultiply(&self) -> anyhow::Result<Self> {
        let api = api()?;
        let mut out = ptr::null_mut();
        let status = unsafe { (api.unpremultiply)(self.ptr, &mut out, END) };
        output(api, status, out, "unpremultiply")
    }

    pub fn extract_area(&self, left: i32, top: i32, width: i32, height: i32) -> anyhow::Result<Self> {
        let api = api()?;
        let mut out = ptr::null_mut();
        let status = unsafe { (api.extract_area)(self.ptr, &mut out, left, top, width, height, END) };
        output(api, status, out, "extract_area")
    }

    /// `flatten({ background })`.
    pub fn flatten(&self, background: &[f64]) -> anyhow::Result<Self> {
        let api = api()?;
        let array = unsafe { (api.array_double_new)(background.as_ptr(), background.len() as c_int) };
        let mut out = ptr::null_mut();
        let status = unsafe { (api.flatten)(self.ptr, &mut out, c"background".as_ptr(), array, END) };
        unsafe { (api.area_unref)(array) };
        output(api, status, out, "flatten")
    }

    pub fn extract_band(&self, band: c_int) -> anyhow::Result<Self> {
        let api = api()?;
        let mut out = ptr::null_mut();
        let status = unsafe { (api.extract_band)(self.ptr, &mut out, band, END) };
        output(api, status, out, "extract_band")
    }

    pub fn bandjoin_const(&self, value: f64) -> anyhow::Result<Self> {
        let api = api()?;
        let mut out = ptr::null_mut();
        let status = unsafe { (api.bandjoin_const1)(self.ptr, &mut out, value, END) };
        output(api, status, out, "bandjoin_const")
    }

    /// the pixels, band interleaved.
    pub fn to_memory(&self) -> anyhow::Result<Vec<u8>> {
        let api = api()?;
        let mut size = 0usize;
        let data = unsafe { (api.write_to_memory)(self.ptr, &mut size) };
        if data.is_null() {
            return Err(error(api, "write_to_memory"));
        }
        let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, size) }.to_vec();
        unsafe { (api.g_free)(data) };
        Ok(bytes)
    }

    /// sharp's jpeg output: mozjpeg-free defaults, optimized huffman coding, only the icc profile kept.
    pub fn jpegsave(&self, path: &Path, quality: i32, subsample_off: bool, progressive: bool) -> anyhow::Result<()> {
        let api = api()?;
        let name = cstring(&path.to_string_lossy())?;
        let status = unsafe {
            (api.jpegsave)(
                self.ptr,
                name.as_ptr(),
                c"Q".as_ptr(),
                quality as c_int,
                c"interlace".as_ptr(),
                progressive as c_int,
                c"subsample_mode".as_ptr(),
                if subsample_off { SUBSAMPLE_OFF } else { SUBSAMPLE_ON },
                c"optimize_coding".as_ptr(),
                1 as c_int,
                c"keep".as_ptr(),
                KEEP_ICC,
                END,
            )
        };
        if status != 0 { Err(error(api, "jpegsave")) } else { Ok(()) }
    }

    /// sharp's webp output defaults: lossy, effort 4, full alpha quality, only the icc profile kept.
    pub fn webpsave(&self, path: &Path, quality: i32) -> anyhow::Result<()> {
        let api = api()?;
        let name = cstring(&path.to_string_lossy())?;
        let status = unsafe {
            (api.webpsave)(
                self.ptr,
                name.as_ptr(),
                c"Q".as_ptr(),
                quality as c_int,
                c"alpha_q".as_ptr(),
                100 as c_int,
                c"effort".as_ptr(),
                4 as c_int,
                c"keep".as_ptr(),
                KEEP_ICC,
                END,
            )
        };
        if status != 0 { Err(error(api, "webpsave")) } else { Ok(()) }
    }

    /// sharp's jxl output defaults: lossy, effort 7, `quality` mapped to a distance like cjxl, only the
    /// icc profile kept.
    pub fn jxlsave(&self, path: &Path, quality: i32, decoding_tier: i32) -> anyhow::Result<()> {
        let api = api()?;
        let jxlsave = api.jxlsave.ok_or_else(|| anyhow::anyhow!("jxlsave: libvips has no JPEG XL support"))?;
        let name = cstring(&path.to_string_lossy())?;
        let quality = f64::from(quality);
        let distance = if quality >= 30.0 {
            0.1 + (100.0 - quality) * 0.09
        } else {
            53.0 / 3000.0 * quality * quality - 23.0 / 20.0 * quality + 25.0
        };
        let status = unsafe {
            jxlsave(
                self.ptr,
                name.as_ptr(),
                c"keep".as_ptr(),
                KEEP_ICC,
                c"distance".as_ptr(),
                distance as c_double,
                c"tier".as_ptr(),
                decoding_tier as c_int,
                c"effort".as_ptr(),
                7 as c_int,
                c"lossless".as_ptr(),
                0 as c_int,
                END,
            )
        };
        if status != 0 { Err(error(api, "jxlsave")) } else { Ok(()) }
    }
}
