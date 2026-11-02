use axum::{
    Json, Router,
    extract::{OriginalUri, RawQuery, Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use serde_json::Value;
use uuid::Uuid;

use imora_assets as assets;
use imora_assets::{
    BulkDelete, BulkUpdate, UpdateAsset,
    asset_metadata::{
        self, AssetCopy, AssetJobs, MetadataBulkDelete, MetadataBulkUpsert, MetadataParams, MetadataUpsert,
    },
};
use imora_core::{
    access::{self, Permission},
    auth::{Auth, Shared, perm},
    db::{
        assets::{find_originals, find_thumbnail},
        raw::Sql,
    },
    error::{ApiError, ApiResult},
    http::{
        Body, Dto, Id, Params, Query, Validator,
        files::{PRIVATE_WITH_CACHE, PRIVATE_WITHOUT_CACHE, SendFile, send_file},
    },
    state::AppState,
};
use imora_media as media;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", post(upload).put(update_all).patch(update_all).delete(delete_all))
        .route("/bulk-upload-check", post(bulk_upload_check))
        .route("/uploads", post(create_upload).get(get_one).put(update).patch(update))
        .route("/uploads/{id}", axum::routing::patch(append_upload).delete(cancel_upload))
        .route("/statistics", get(statistics))
        .route("/favorites", put(update_favorites).get(get_one).patch(update))
        // gallery's `:id` routes answer the other methods of these paths, with a uuid error.
        .route("/jobs", post(run_jobs).get(get_one).put(update).patch(update))
        .route("/copy", put(copy).get(get_one).patch(update))
        .route("/metadata", put(upsert_bulk).delete(delete_bulk).get(get_one).patch(update))
        .route("/{id}", get(get_one).put(update).patch(update))
        .route("/{id}/metadata", get(metadata).put(upsert_metadata))
        .route("/{id}/edits", get(edits_get).put(edits_create).delete(edits_remove))
        .route("/{id}/trim", get(trim_get).put(trim_set).delete(trim_remove))
        .route("/{id}/adjust", get(adjust_get).put(adjust_set).delete(adjust_remove))
        .route("/{id}/metadata/{key}", get(metadata_key).delete(delete_metadata_key))
        .route("/{id}/ocr", get(ocr))
        .route("/{id}/depth", get(depth))
        .route("/{id}/original", get(original))
        .route("/{id}/thumbnail", get(thumbnail))
        .route("/{id}/video/stream/main.m3u8", get(hls_main).delete(hls_end_main))
        .route("/{id}/video/stream/{sessionId}", delete(hls_end))
        .route("/{id}/video/stream/{sessionId}/{variantIndex}/playlist.m3u8", get(hls_media))
        .route("/{id}/video/stream/{sessionId}/{variantIndex}/{filename}", get(hls_segment))
        .route("/{id}/video/playback", get(playback))
}

/// `getAssetInfo`, `spaceId` is read raw like `@Query('spaceId')`.
async fn get_one(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetRead>>,
    Id(id): Id,
    RawQuery(query): RawQuery,
) -> ApiResult<Json<Value>> {
    let space = query.as_deref().and_then(|q| {
        url::form_urlencoded::parse(q.as_bytes()).find(|(key, _)| key == "spaceId").map(|(_, value)| value.into_owned())
    });
    Ok(Json(assets::get(&mut state.db(), &auth, id, space.as_deref()).await?))
}

async fn update_favorites(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Body(dto): Body<imora_assets::FavoriteUpdate>,
) -> ApiResult<StatusCode> {
    assets::update_favorites(&mut state.db(), &auth, &dto.ids, dto.is_favorite).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn update(
    State(state): State<AppState>,
    auth: Auth<perm::AssetUpdate>,
    Id(id): Id,
    Body(dto): Body<UpdateAsset>,
) -> ApiResult<Json<Value>> {
    Ok(Json(assets::update(&state, &auth, id, dto).await?))
}

async fn update_all(
    State(state): State<AppState>,
    auth: Auth<perm::AssetUpdate>,
    Body(dto): Body<BulkUpdate>,
) -> ApiResult<StatusCode> {
    assets::update_all(&state, &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_all(
    State(state): State<AppState>,
    auth: Auth<perm::AssetDelete>,
    Body(dto): Body<BulkDelete>,
) -> ApiResult<StatusCode> {
    assets::delete_all(&state, &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn ocr(State(state): State<AppState>, auth: Auth<perm::AssetRead>, Id(id): Id) -> ApiResult<Response> {
    let body = assets::ocr(&mut state.db(), &auth, id).await?;
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

/// `viewAssetDepth`: the spatial scene depth map, through shared links too.
async fn depth(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetView>>,
    Id(id): Id,
    request: Request,
) -> ApiResult<Response> {
    let path = assets::spatial_scene::depth_map(&mut state.db(), &auth, id).await?;
    let options = SendFile {
        content_type: Some("image/png"),
        cache_control: PRIVATE_WITH_CACHE,
        file_name: None,
        disposition: "inline",
    };
    send_file(std::path::Path::new(&path), request, options).await
}

/// `playbackVideo`: the transcoded video when there is one, the original otherwise.
async fn playback(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetView>>,
    Id(id): Id,
    request: Request,
) -> ApiResult<Response> {
    let mut db = state.db();
    access::require(&mut db, &auth, Permission::AssetView, &[id]).await?;
    let mut sql = Sql::default();
    let asset = sql.param(id);
    sql.push(&format!(
        r#"select "asset"."originalPath", (select "asset_file"."path" from "asset_file" where "asset_file"."assetId" = "asset"."id"
          and "asset_file"."type" = 'encoded_video' order by "asset_file"."isEdited" desc limit 1) as "encodedVideoPath"
        from "asset" where "asset"."id" = {asset}::uuid and "asset"."type" = 'VIDEO'"#
    ));
    let row = sql.text_rows(&mut db).await?.into_iter().next();
    let Some(row) = row else {
        return Err(ApiError::not_found_message("Asset not found or asset is not a video"));
    };
    let mut columns = row.into_iter();
    let original = columns.next().flatten().unwrap_or_default();
    let encoded = columns.next().flatten().filter(|p| !p.is_empty());
    // the original answers under the encode's url until the encode lands, so it is revalidated.
    let cache_control = if encoded.is_some() { PRIVATE_WITH_CACHE } else { PRIVATE_WITHOUT_CACHE };
    let path = encoded.unwrap_or(original);
    let options =
        SendFile { content_type: Some(media::lookup(&path)), cache_control, file_name: None, disposition: "inline" };
    send_file(std::path::Path::new(&path), request, options).await
}

const SIZES: [&str; 4] = ["original", "fullsize", "preview", "thumbnail"];

/// `AssetMediaOptionsDto`.
pub struct MediaOptions {
    size: Option<String>,
    edited: bool,
}

impl Dto for MediaOptions {
    fn validate(v: &mut Validator) -> Self {
        Self { size: v.optional_enum("size", &SIZES), edited: v.optional_stringbool("edited").unwrap_or(false) }
    }
}

/// preference of `accept` for `media_type`, the highest matching q value.
fn quality(accept: &str, media_type: &str) -> f32 {
    let (kind, _) = media_type.split_once('/').unwrap_or((media_type, ""));
    accept
        .split(',')
        .filter_map(|range| {
            let mut parts = range.split(';').map(str::trim);
            let pattern = parts.next()?;
            let q = parts.find_map(|p| p.strip_prefix("q=")).and_then(|q| q.parse().ok()).unwrap_or(1.0);
            let matches = pattern == "*/*" || pattern == media_type || pattern == format!("{kind}/*");
            matches.then_some(q)
        })
        .fold(0.0, f32::max)
}

/// express `res.redirect`: a 302 whose body depends on what the client accepts.
fn redirect(headers: &HeaderMap, method: &Method, location: &str) -> Response {
    express_redirect(StatusCode::FOUND, headers, method, location)
}

/// express `res.redirect(status, location)`, with the body negotiated on `Accept`.
pub(crate) fn express_redirect(status: StatusCode, headers: &HeaderMap, method: &Method, location: &str) -> Response {
    let reason = status.canonical_reason().unwrap_or_default();
    let location = crate::encode_url(location);
    let accept = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok());
    let (text, html) = match accept {
        None => (1.0, 1.0),
        Some(accept) => (quality(accept, "text/plain"), quality(accept, "text/html")),
    };

    let (content_type, body) = if text > 0.0 && text >= html {
        (Some("text/plain; charset=utf-8"), format!("{reason}. Redirecting to {location}"))
    } else if html > 0.0 {
        let escaped = location
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&#39;");
        (Some("text/html; charset=utf-8"), format!("<p>{reason}. Redirecting to {escaped}</p>"))
    } else {
        (None, String::new())
    };

    let mut response = (status, [(header::LOCATION, location), (header::VARY, "Accept".into())]).into_response();
    if let Some(content_type) = content_type {
        response.headers_mut().insert(header::CONTENT_TYPE, content_type.parse().unwrap());
    }
    if method != Method::HEAD {
        *response.body_mut() = body.into();
    }
    response
}

/// the query string of `uri` with `size` removed or replaced, as `URLSearchParams` writes it.
fn search_without_size(query: Option<&str>, size: Option<&str>) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    let mut replaced = false;
    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        if key == "size" {
            // `URLSearchParams.set` replaces the first value in place and drops the others.
            if let (Some(size), false) = (size, replaced) {
                serializer.append_pair("size", size);
                replaced = true;
            }
            continue;
        }
        serializer.append_pair(&key, &value);
    }
    if let (Some(size), false) = (size, replaced) {
        serializer.append_pair("size", size);
    }
    serializer.finish()
}

async fn thumbnail(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetView>>,
    Id(id): Id,
    Query(options): Query<MediaOptions>,
    OriginalUri(uri): OriginalUri,
    request: Request,
) -> ApiResult<Response> {
    let (headers, method) = (request.headers().clone(), request.method().clone());

    if options.size.as_deref() == Some("original") {
        tracing::warn!("calling the thumbnail endpoint with size=original is deprecated");
        return Ok(redirect(&headers, &method, &format!("original?{}", search_without_size(uri.query(), None))));
    }

    let mut db = state.db();
    access::require(&mut db, &auth, Permission::AssetView, &[id]).await?;

    // links always serve the edited version.
    let edited = options.edited || auth.shared_link.is_some();
    let size = options.size.as_deref().unwrap_or("thumbnail");
    let file = find_thumbnail(&mut db, id, size, edited).await?;

    if size == "fullsize" && media::is_web_supported_image(&file.original_path) && !edited {
        return Ok(redirect(&headers, &method, &format!("original?{}", search_without_size(uri.query(), None))));
    }
    if options.size.as_deref() == Some("fullsize") && file.path.is_none() {
        let search = search_without_size(uri.query(), Some("preview"));
        return Ok(redirect(&headers, &method, &format!("{}?{search}", uri.path())));
    }

    let path = file.path.ok_or_else(|| ApiError::not_found_message("Asset media not found"))?;
    // links hiding metadata name the file after the asset id.
    let id_text = id.to_string();
    let base = if auth.shows_metadata() { media::file_stem(&file.original_file_name) } else { &id_text };
    let file_name = format!("{base}_{size}{}", media::extension(&path));
    let options = SendFile {
        content_type: Some(media::lookup(&path)),
        cache_control: PRIVATE_WITH_CACHE,
        file_name: Some(&file_name),
        disposition: "inline",
    };
    send_file(std::path::Path::new(&path), request, options).await
}

/// `AssetDownloadOriginalDto`.
pub struct OriginalOptions {
    edited: bool,
    download: bool,
}

impl Dto for OriginalOptions {
    fn validate(v: &mut Validator) -> Self {
        Self {
            edited: v.optional_stringbool("edited").unwrap_or(false),
            download: v.optional_stringbool("download").unwrap_or(false),
        }
    }
}

async fn original(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetDownload>>,
    Id(id): Id,
    Query(options): Query<OriginalOptions>,
    request: Request,
) -> ApiResult<Response> {
    let mut db = state.db();
    access::require(&mut db, &auth, Permission::AssetDownload, &[id]).await?;

    let edited = options.edited || auth.shared_link.is_some();
    let (_, name, original_path, edited_path) = find_originals(&mut db, &[id], edited)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::internal("no result"))?;
    let path = edited_path.unwrap_or(original_path);
    let file_name = format!("{}{}", media::file_stem(&name), media::extension(&path));
    let options = SendFile {
        content_type: Some(media::lookup(&path)),
        cache_control: PRIVATE_WITH_CACHE,
        file_name: Some(&file_name),
        disposition: if options.download { "attachment" } else { "inline" },
    };
    send_file(std::path::Path::new(&path), request, options).await
}

async fn statistics(
    State(state): State<AppState>,
    auth: Auth<perm::AssetStatistics>,
    Query(query): Query<imora_admin::admin_users::AssetStats>,
) -> ApiResult<Json<serde_json::Value>> {
    Ok(Json(imora_admin::admin_users::own_statistics(&mut state.db(), &auth, query).await?))
}

/// `uploadAsset`: the guard, `AssetUploadInterceptor`, multer, then the file and body pipes.
async fn upload(State(state): State<AppState>, request: Request) -> ApiResult<Response> {
    use axum::extract::FromRequestParts;

    use imora_upload::{self as upload, ASSET_DATA, SIDECAR_DATA, multer};

    let (mut parts, body) = request.into_parts();
    let multipart = multer::is_multipart(&parts.headers);
    let mut body = Some(body);
    // express' body parsers run before nest's guard.
    let parsed =
        if multipart { None } else { imora_core::http::body::read(&parts.headers, body.take().unwrap()).await? };

    let auth = Auth::<Shared<perm::AssetUpload>>::from_request_parts(&mut parts, &state).await?;

    let checksum = parts.headers.get("x-imora-checksum").and_then(|v| v.to_str().ok());
    if let Some(duplicate) = upload::duplicate_by_header(&state, &auth, checksum).await? {
        return Ok((StatusCode::OK, Json(duplicate)).into_response());
    }

    let form = match body.take().filter(|_| multipart) {
        Some(body) => {
            let mut storage = upload::AssetStorage { state: &state, auth: &auth };
            multer::parse(&parts.headers, body, &[(ASSET_DATA, 1), (SIDECAR_DATA, 1)], &mut storage).await?
        }
        None => None,
    };
    let (files, fields) = match form {
        Some(form) => (Some(form.files), Some(Value::Object(form.body))),
        None => (None, parsed),
    };
    let discard = |files: &Option<multer::Files>| {
        for file in files.iter().flat_map(|f| f.values()).flatten() {
            let _ = std::fs::remove_file(&file.path);
        }
    };

    let dto = match imora_core::http::validate::parse::<upload::AssetMediaCreate>(fields.as_ref()) {
        Ok(dto) => dto,
        Err(error) => {
            discard(&files);
            return Err(error);
        }
    };
    let Some(file) = files.as_ref().and_then(|files| files.get(ASSET_DATA)).and_then(|list| list.first()) else {
        let empty = files.as_ref().is_none_or(|files| files.is_empty());
        discard(&files);
        return Err(ApiError::bad_request(if empty {
            "File is required"
        } else {
            "Field(s) assetData should not be empty"
        }));
    };
    let sidecar = files.as_ref().and_then(|files| files.get(SIDECAR_DATA)).and_then(|list| list.first());

    let (created, response) = upload::upload_asset(&state, &auth, dto, upload::Uploaded { file, sidecar }).await?;
    let status = if created { StatusCode::CREATED } else { StatusCode::OK };
    Ok((status, Json(response)).into_response())
}

/// imora's resumable upload: a session, then the raw file in chunks, for clients that cannot hold a second copy of
/// a large file to wrap it in multipart.
async fn create_upload(State(state): State<AppState>, request: Request) -> ApiResult<Response> {
    use axum::extract::FromRequestParts;

    let (mut parts, body) = request.into_parts();
    let parsed = imora_core::http::body::read(&parts.headers, body).await?;
    let auth = Auth::<Shared<perm::AssetUpload>>::from_request_parts(&mut parts, &state).await?;
    let (status, response) = imora_upload::sessions::create(&state, &auth, parsed).await?;
    Ok((status, Json(response)).into_response())
}

async fn append_upload(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetUpload>>,
    Id(id): Id,
    headers: HeaderMap,
    body: axum::body::Body,
) -> ApiResult<Response> {
    let offset = headers.get("upload-offset").and_then(|value| value.to_str().ok()?.parse().ok());
    let (status, response) = imora_upload::sessions::append(&state, &auth, id, offset, body).await?;
    Ok((status, Json(response)).into_response())
}

async fn cancel_upload(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetUpload>>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    imora_upload::sessions::cancel(&state, &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `checkBulkUpload`.
async fn bulk_upload_check(
    State(state): State<AppState>,
    auth: Auth<perm::AssetUpload>,
    Body(dto): Body<imora_upload::BulkUploadCheck>,
) -> ApiResult<Json<Value>> {
    Ok(Json(imora_upload::bulk_upload_check(&state, &auth, dto).await?))
}

async fn run_jobs(
    State(state): State<AppState>,
    auth: Auth<perm::AssetJobCreate>,
    Body(dto): Body<AssetJobs>,
) -> ApiResult<StatusCode> {
    asset_metadata::run_jobs(&state, &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn copy(
    State(state): State<AppState>,
    auth: Auth<perm::AssetCopy>,
    Body(dto): Body<AssetCopy>,
) -> ApiResult<StatusCode> {
    asset_metadata::copy(&state, &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn upsert_bulk(
    State(state): State<AppState>,
    auth: Auth<perm::AssetUpdate>,
    Body(dto): Body<MetadataBulkUpsert>,
) -> ApiResult<Json<Value>> {
    Ok(Json(asset_metadata::upsert_bulk(&mut state.db(), &auth, dto).await?))
}

async fn delete_bulk(
    State(state): State<AppState>,
    auth: Auth<perm::AssetUpdate>,
    Body(dto): Body<MetadataBulkDelete>,
) -> ApiResult<StatusCode> {
    asset_metadata::delete_bulk(&mut state.db(), &auth, dto).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn metadata(State(state): State<AppState>, auth: Auth<perm::AssetRead>, Id(id): Id) -> ApiResult<Json<Value>> {
    Ok(Json(asset_metadata::get(&mut state.db(), &auth, id).await?))
}

async fn upsert_metadata(
    State(state): State<AppState>,
    auth: Auth<perm::AssetUpdate>,
    Id(id): Id,
    Body(dto): Body<MetadataUpsert>,
) -> ApiResult<Json<Value>> {
    Ok(Json(asset_metadata::upsert_one(&mut state.db(), &auth, id, dto).await?))
}

async fn metadata_key(
    State(state): State<AppState>,
    auth: Auth<perm::AssetRead>,
    Params(params): Params<MetadataParams>,
) -> ApiResult<Json<Value>> {
    Ok(Json(asset_metadata::get_key(&mut state.db(), &auth, params).await?))
}

async fn delete_metadata_key(
    State(state): State<AppState>,
    auth: Auth<perm::AssetUpdate>,
    Params(params): Params<MetadataParams>,
) -> ApiResult<StatusCode> {
    asset_metadata::delete_key(&mut state.db(), &auth, params).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn edits_get(
    State(state): State<AppState>,
    auth: Auth<perm::AssetEditGet>,
    Id(id): Id,
) -> ApiResult<Json<Value>> {
    Ok(Json(imora_assets::edits::get(&mut state.db(), &auth, id).await?))
}

async fn edits_create(
    State(state): State<AppState>,
    auth: Auth<perm::AssetEditCreate>,
    Id(id): Id,
    Body(dto): Body<imora_assets::edits::EditsCreate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(imora_assets::edits::create(&state, &auth, id, dto).await?))
}

async fn edits_remove(
    State(state): State<AppState>,
    auth: Auth<perm::AssetEditDelete>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    imora_assets::edits::remove(&state, &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn trim_get(State(state): State<AppState>, auth: Auth<perm::AssetEditGet>, Id(id): Id) -> ApiResult<Json<Value>> {
    Ok(Json(imora_assets::trim::get(&mut state.db(), &auth, id).await?))
}

async fn trim_set(
    State(state): State<AppState>,
    auth: Auth<perm::AssetEditCreate>,
    Id(id): Id,
    Body(dto): Body<imora_assets::trim::TrimUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(imora_assets::trim::set(&state, &auth, id, dto).await?))
}

async fn trim_remove(
    State(state): State<AppState>,
    auth: Auth<perm::AssetEditDelete>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    imora_assets::trim::remove(&state, &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn adjust_get(
    State(state): State<AppState>,
    auth: Auth<perm::AssetEditGet>,
    Id(id): Id,
) -> ApiResult<Json<Value>> {
    Ok(Json(imora_assets::adjust::get(&mut state.db(), &auth, id).await?))
}

async fn adjust_set(
    State(state): State<AppState>,
    auth: Auth<perm::AssetEditCreate>,
    Id(id): Id,
    Body(dto): Body<imora_assets::adjust::AdjustUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(imora_assets::adjust::set(&state, &auth, id, dto).await?))
}

async fn adjust_remove(
    State(state): State<AppState>,
    auth: Auth<perm::AssetEditDelete>,
    Id(id): Id,
) -> ApiResult<StatusCode> {
    imora_assets::adjust::remove(&state, &auth, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `HlsSessionParamDto`.
struct HlsSession {
    id: Uuid,
    session: Uuid,
}

impl Dto for HlsSession {
    fn validate(v: &mut Validator) -> Self {
        Self { id: v.uuid("id"), session: v.uuid("sessionId") }
    }
}

/// `HlsVariantParamDto`, and `HlsSegmentParamDto` with a file name.
struct HlsVariant {
    id: Uuid,
    session: Uuid,
    variant: i64,
    filename: Option<String>,
}

fn hls_variant(v: &mut Validator, with_file: bool) -> HlsVariant {
    let id = v.uuid("id");
    let session = v.uuid("sessionId");
    let variant = v.coerced_int("variantIndex", 0);
    let filename =
        with_file.then(|| v.regex_string("filename", r"^(init\.mp4|seg_\d+\.m4s)$", "Invalid HLS segment filename"));
    HlsVariant { id, session, variant: variant.unwrap_or(0), filename: filename.flatten() }
}

struct HlsMediaParams(HlsVariant);
struct HlsSegmentParams(HlsVariant);

impl Dto for HlsMediaParams {
    fn validate(v: &mut Validator) -> Self {
        Self(hls_variant(v, false))
    }
}

impl Dto for HlsSegmentParams {
    fn validate(v: &mut Validator) -> Self {
        Self(hls_variant(v, true))
    }
}

/// `HlsPlaylistHeaderDto` and `HlsSegmentHeaderDto`.
struct HlsPosition(Option<f64>);
struct HlsInitSegment(Option<i64>);

impl Dto for HlsPosition {
    fn validate(v: &mut Validator) -> Self {
        Self(v.coerced_number("x-imora-hls-pos", 0.0, f64::MAX, true))
    }
}

impl Dto for HlsInitSegment {
    fn validate(v: &mut Validator) -> Self {
        Self(v.optional_coerced_int("x-imora-hls-msn", 0, i64::MAX))
    }
}

/// the request headers as the object nest hands a `@Headers()` dto.
fn header_dto<T: Dto>(headers: &HeaderMap) -> ApiResult<T> {
    let map = headers
        .iter()
        .filter_map(|(name, value)| Some((name.as_str().to_string(), Value::String(value.to_str().ok()?.to_string()))))
        .collect();
    imora_core::http::validate::parse_query(&map)
}

/// express `res.send` of a playlist: the charset, a strong etag and 304 when it still matches.
fn playlist(headers: &HeaderMap, text: String) -> Response {
    let tag = imora_core::http::middleware::etag(text.as_bytes());
    let cache = [(header::CACHE_CONTROL, "no-cache")];
    if imora_core::http::middleware::is_fresh(headers, &tag) {
        return (StatusCode::NOT_MODIFIED, cache, [(header::ETAG, tag)]).into_response();
    }
    let content_type = format!("{}; charset=utf-8", imora_assets::hls::PLAYLIST_CONTENT_TYPE);
    (cache, [(header::CONTENT_TYPE, content_type), (header::ETAG, tag)], text).into_response()
}

/// nest sets a route's `@Header` once the guards pass, so errors past authentication carry it too.
fn no_cache(result: ApiResult<Response>) -> Response {
    let mut response = result.unwrap_or_else(IntoResponse::into_response);
    response.headers_mut().insert(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-cache"));
    response
}

async fn hls_main(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetView>>,
    id: Result<Id, ApiError>,
    headers: HeaderMap,
) -> Response {
    no_cache(async { Ok(playlist(&headers, imora_assets::hls::main_playlist(&state, &auth, id?.0).await?)) }.await)
}

async fn hls_media(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetView>>,
    params: Result<Params<HlsMediaParams>, ApiError>,
    headers: HeaderMap,
) -> Response {
    no_cache(
        async {
            let Params(HlsMediaParams(params)) = params?;
            let HlsPosition(position) = header_dto(&headers)?;
            let text =
                imora_assets::hls::media_playlist(&state, &auth, params.id, params.session, params.variant, position)
                    .await?;
            Ok(playlist(&headers, text))
        }
        .await,
    )
}

async fn hls_segment(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetView>>,
    Params(HlsSegmentParams(params)): Params<HlsSegmentParams>,
    request: Request,
) -> ApiResult<Response> {
    let HlsInitSegment(init) = header_dto(request.headers())?;
    let filename = params.filename.unwrap_or_default();
    let path = imora_assets::hls::segment(&state, &auth, params.id, params.session, params.variant, &filename, init)
        .await
        .map_err(ApiError::in_send_file)?;
    let options = SendFile {
        content_type: Some("video/mp4"),
        cache_control: PRIVATE_WITH_CACHE,
        file_name: None,
        disposition: "inline",
    };
    send_file(&path, request, options).await
}

async fn hls_end(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetView>>,
    Params(params): Params<HlsSession>,
) -> ApiResult<StatusCode> {
    imora_assets::hls::end_session(&state, &auth, params.id, params.session).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE :id/video/stream/:sessionId` with `main.m3u8` as the session.
async fn hls_end_main(
    State(state): State<AppState>,
    auth: Auth<Shared<perm::AssetView>>,
    axum::extract::Path(params): axum::extract::Path<std::collections::HashMap<String, String>>,
) -> ApiResult<StatusCode> {
    let mut map: serde_json::Map<String, Value> = params.into_iter().map(|(k, v)| (k, Value::String(v))).collect();
    map.insert("sessionId".into(), Value::String("main.m3u8".into()));
    let params: HlsSession = imora_core::http::validate::parse_query(&map)?;
    imora_assets::hls::end_session(&state, &auth, params.id, params.session).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_the_size_parameter_like_url_search_params() {
        assert_eq!(search_without_size(Some("size=original&c=a%20b"), None), "c=a+b");
        assert_eq!(search_without_size(Some("c=1&size=fullsize&size=x"), Some("preview")), "c=1&size=preview");
        assert_eq!(search_without_size(Some("c=1"), Some("preview")), "c=1&size=preview");
    }

    #[test]
    fn negotiates_like_express() {
        assert!(
            quality("text/html,application/xhtml+xml,*/*;q=0.8", "text/html")
                > quality("text/html,*/*;q=0.8", "text/plain")
        );
        assert_eq!(quality("image/*", "text/plain"), 0.0);
    }
    #[test]
    fn upload_sessions_route_beside_the_id_routes() {
        let _ = router();
    }
}
