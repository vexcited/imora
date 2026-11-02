//! gallery's `StorageTemplateService`: originals moved into the library folder under the admin's
//! handlebars template, through `StorageCore.moveFile` and its move history.

use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value, json};

use super::{db, worker::JobStatus};
use imora_core::{state::AppState, storage as storage_core};
use imora_js::luxon::{self, DateTime};

/// `storageTokens`, every luxon token a template may use.
const TOKENS: [&str; 19] =
    ["s", "ss", "SSS", "m", "mm", "d", "dd", "W", "WW", "h", "hh", "H", "HH", "y", "yy", "M", "MM", "MMM", "MMMM"];

/// `DatabaseLock.StorageTemplateMigration`, shared with gallery's workers.
const LOCK: i64 = 420;

/// `sanitize-filename` 1.6.4 with an empty replacement.
pub fn sanitize(input: &str) -> String {
    let mut s: String = input
        .chars()
        .filter(|c| !matches!(c, '/' | '?' | '<' | '>' | '\\' | ':' | '*' | '|' | '"'))
        .filter(|c| !matches!(*c as u32, 0x00..=0x1f | 0x80..=0x9f))
        .collect();
    if !s.is_empty() && s.chars().all(|c| c == '.') {
        s.clear();
    }
    static RESERVED: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\..*)?$").unwrap());
    if RESERVED.is_match(&s) {
        s.clear();
    }
    let trimmed = s.trim_end_matches(['.', ' ']).len();
    s.truncate(trimmed);
    // `truncate-utf8-bytes`, whole characters within 255 bytes.
    let mut out = String::new();
    for c in s.chars() {
        if out.len() + c.len_utf8() > 255 {
            break;
        }
        out.push(c);
    }
    out
}

/// node `path.normalize`, `..` resolved without touching the disk.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// whether `full` is strictly below `root`, by components like node's `path.relative`.
fn inside(root: &Path, full: &Path) -> bool {
    full.strip_prefix(normalize(root)).is_ok_and(|relative| relative.components().next().is_some())
}

/// node `path.extname` with gallery's dotfile case, `getFilenameExtension`.
fn filename_extension(path: &str) -> String {
    imora_media::extension(path).to_string()
}

/// node `path.basename(path, ext)`.
fn basename(path: &str, ext: &str) -> String {
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
    if !ext.is_empty() && name.len() > ext.len() && name.ends_with(ext) {
        name[..name.len() - ext.len()].to_string()
    } else {
        name.to_string()
    }
}

struct Template {
    raw: String,
    needs_album: bool,
    needs_album_metadata: bool,
}

impl Template {
    fn new(raw: &str) -> Self {
        Self {
            raw: raw.to_string(),
            needs_album: raw.contains("album"),
            needs_album_metadata: raw.contains("album-startDate") || raw.contains("album-endDate"),
        }
    }

    /// `render`: handlebars in strict mode with html escaping, then collapsed slashes.
    fn render(&self, substitutions: Map<String, Value>) -> anyhow::Result<String> {
        let mut handlebars = handlebars::Handlebars::new();
        handlebars.set_strict_mode(true);
        handlebars.register_template_string("t", &self.raw)?;
        let rendered = handlebars.render("t", &Value::Object(substitutions))?;
        static SLASHES: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"/{2,}").unwrap());
        Ok(SLASHES.replace_all(&rendered, "/").into_owned())
    }
}

struct Album {
    name: Option<String>,
    start: Option<DateTime>,
    end: Option<DateTime>,
}

/// a postgres `date` as node-postgres reads it, local midnight.
fn local_date(value: &Value) -> Option<DateTime> {
    let text = value.as_str()?;
    let date: jiff::civil::Date = text.get(..10)?.parse().ok()?;
    let civil = luxon::Civil {
        year: date.year().into(),
        month: date.month().into(),
        day: date.day().into(),
        ..Default::default()
    };
    DateTime::from_object(civil, luxon::system_zone())
}

/// the first album holding the asset, with its date range when the template uses it.
async fn album(state: &AppState, template: &Template, asset: &Value) -> anyhow::Result<Album> {
    let none = Album { name: None, start: None, end: None };
    if !template.needs_album {
        return Ok(none);
    }
    let owner = asset["ownerId"].as_str().unwrap_or_default();
    let id = asset["id"].as_str().unwrap_or_default();
    let albums = db::rows(
        state,
        r#"select "album".* from "album" where ((exists (select 1 as "exists" from "album_asset" where "album_asset"."albumId" = "album"."id" and "album_asset"."assetId" = $2::uuid) and (exists (select from "album_user" where "album_user"."albumId" = "album"."id" and "album_user"."userId" = $1::uuid) or ("album"."id" in (select "shared_space_album"."albumId" as "id" from "shared_space_album" inner join "album" on "album"."id" = "shared_space_album"."albumId" where "album"."deletedAt" is null and "shared_space_album"."spaceId" in (select "shared_space"."id" from "shared_space" where "shared_space"."createdById" = $1::uuid union select "shared_space_member"."spaceId" as "id" from "shared_space_member" where "shared_space_member"."userId" = $1::uuid)) and exists (select 1 as "exists" from "asset" where "asset"."id" = $2::uuid and "asset"."visibility" in ('archive', 'timeline'))))) or (exists (select 1 as "exists" from "shared_space_album" inner join "album_space_asset" on "album_space_asset"."albumId" = "shared_space_album"."albumId" and "album_space_asset"."spaceId" = "shared_space_album"."spaceId" inner join "shared_space_member" on "shared_space_member"."spaceId" = "shared_space_album"."spaceId" and "shared_space_member"."userId" = $1::uuid where "shared_space_album"."albumId" = "album"."id" and "album_space_asset"."assetId" = $2::uuid) and exists (select 1 as "exists" from "asset" where "asset"."id" = $2::uuid and "asset"."visibility" in ('archive', 'timeline')))) and "album"."deletedAt" is null order by "album"."createdAt" desc"#,
        vec![owner.to_owned(), id.to_owned()],
    )
    .await?;
    let Some(first) = albums.first() else { return Ok(none) };
    let name = first["albumName"].as_str().filter(|n| !n.is_empty()).map(str::to_string);
    let (mut start, mut end) = (None, None);
    if template.needs_album_metadata {
        let metadata = db::rows(
            state,
            r#"select min(("asset"."localDateTime" AT TIME ZONE 'UTC'::text)::date) as "startDate", max(("asset"."localDateTime" AT TIME ZONE 'UTC'::text)::date) as "endDate" from "asset" inner join (select "album_asset"."albumId" as "albumId", "album_asset"."assetId" as "assetId" from "album_asset" where "album_asset"."albumId" in ($1::uuid)) as "album_members" on "album_members"."assetId" = "asset"."id" where "asset"."visibility" in ('archive', 'timeline') and "asset"."deletedAt" is null group by "album_members"."albumId""#,
            vec![first["id"].as_str().unwrap_or_default().to_owned()],
        )
        .await?;
        if let Some(row) = metadata.first() {
            start = local_date(&row["startDate"]);
            end = local_date(&row["endDate"]);
        }
    }
    Ok(Album { name, start, end })
}

/// `getTemplatePath`: where the template puts the asset, numbered past existing files.
async fn template_path(
    state: &AppState,
    template: &Template,
    asset: &Value,
    storage_label: Option<&str>,
    filename: &str,
    still: Option<&Value>,
) -> anyhow::Result<String> {
    let source = asset["originalPath"].as_str().unwrap_or_default().to_string();
    let without_extension = basename(filename, &filename_extension(filename));
    let raw_extension = filename_extension(&source).rsplit('.').next().unwrap_or_default().to_string();
    let sanitized = sanitize(&basename(&without_extension, &format!(".{raw_extension}")));
    let mut extension = raw_extension.to_lowercase();
    let owner = asset["ownerId"].as_str().unwrap_or_default();
    let root =
        state.config.media_location.join("library").join(storage_label.filter(|l| !l.is_empty()).unwrap_or(owner));
    extension = match extension.as_str() {
        "jpeg" | "jpe" => "jpg".into(),
        "tif" => "tiff".into(),
        "3gpp" => "3gp".into(),
        "mpeg" | "mpe" => "mpg".into(),
        "m2ts" | "m2t" => "mts".into(),
        _ => extension,
    };

    let subject = still.unwrap_or(asset);
    let album = album(state, template, subject).await?;
    let created = subject["fileCreatedAt"]
        .as_str()
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .map(|t| t.as_millisecond())
        .unwrap_or(0);
    let dt = DateTime::from_millis(created, luxon::system_zone());
    let id = subject["id"].as_str().unwrap_or_default();
    let is_image = subject["type"] == "IMAGE";
    let text = |key: &str| subject[key].as_str().unwrap_or_default().to_string();
    let album_name = album.name.as_deref().map(|name| {
        static DOTS: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"\.+").unwrap());
        sanitize(&DOTS.replace_all(name, ""))
    });
    let mut substitutions = Map::new();
    for (key, value) in [
        ("filename", sanitized.clone()),
        ("ext", extension.clone()),
        ("filetype", if is_image { "IMG" } else { "VID" }.into()),
        ("filetypefull", if is_image { "IMAGE" } else { "VIDEO" }.into()),
        ("assetId", id.to_string()),
        ("assetIdShort", id.chars().rev().take(12).collect::<Vec<_>>().into_iter().rev().collect()),
        ("album", album_name.clone().filter(|n| !n.is_empty()).unwrap_or_default()),
        ("make", sanitize(&text("make"))),
        ("model", sanitize(&text("model"))),
        ("lensModel", sanitize(&text("lensModel"))),
    ] {
        substitutions.insert(key.into(), json!(value));
    }
    for token in TOKENS {
        substitutions.insert(token.into(), json!(dt.format_token(token)));
        if album.name.is_some() {
            let format = |date: &Option<DateTime>| date.as_ref().map(|d| d.format_token(token)).unwrap_or_default();
            substitutions.insert(format!("album-startDate-{token}"), json!(format(&album.start)));
            substitutions.insert(format!("album-endDate-{token}"), json!(format(&album.end)));
        }
    }

    let storage_path = template.render(substitutions)?;
    let full = normalize(&root.join(storage_path.trim_start_matches('/')));
    let mut full_text = full.to_string_lossy().into_owned();
    // node keeps a trailing separator through `normalize`.
    if storage_path.ends_with('/') {
        full_text.push('/');
    }
    let mut destination = format!("{full_text}.{extension}");
    if !inside(&root, &full) {
        tracing::warn!(
            "Skipped attempt to access an invalid path: {full_text}. Path should be inside {}",
            root.display()
        );
        return Ok(source);
    }
    if source == destination {
        return Ok(source);
    }
    // a `+n` suffix from an earlier move means the asset is already in place.
    if source.starts_with(&full_text) && source.ends_with(&format!(".{extension}")) {
        let diff = source.replacen(&full_text, "", 1).replacen(&format!(".{extension}"), "", 1);
        static ANNOTATION: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"^\+[0-9]+$").unwrap());
        if ANNOTATION.is_match(&diff) {
            return Ok(source);
        }
    }
    let mut count = 0;
    while Path::new(&destination).exists() {
        count += 1;
        destination = format!("{full_text}+{count}.{extension}");
    }
    Ok(destination)
}

/// `moveAsset`: the original, then its sidecar next to it, under the shared advisory lock.
async fn move_asset(
    state: &AppState,
    template: &Template,
    asset: &Value,
    storage_label: Option<&str>,
    filename: &str,
    still: Option<&Value>,
) -> anyhow::Result<()> {
    let original = asset["originalPath"].as_str().unwrap_or_default();
    let encoded = state.config.media_location.join("encoded-video");
    if asset["isExternal"] == true
        || original.starts_with(&*encoded.to_string_lossy())
        || !Path::new(original).is_absolute()
    {
        return Ok(());
    }

    let mut db = state.db();
    let mut tx = db.transaction().await?;
    let mut lock = imora_core::db::raw::Sql::default();
    lock.push(&format!("select pg_advisory_lock({LOCK})"));
    lock.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    let result = locked_move(state, template, asset, storage_label, filename, still).await;
    let mut unlock = imora_core::db::raw::Sql::default();
    unlock.push(&format!("select pg_advisory_unlock({LOCK})"));
    unlock.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    result
}

async fn locked_move(
    state: &AppState,
    template: &Template,
    asset: &Value,
    storage_label: Option<&str>,
    filename: &str,
    still: Option<&Value>,
) -> anyhow::Result<()> {
    let id = asset["id"].as_str().unwrap_or_default();
    let old = asset["originalPath"].as_str().unwrap_or_default();
    let new = match template_path(state, template, asset, storage_label, filename, still).await {
        Ok(path) => path,
        Err(error) => {
            tracing::error!("Unable to get template path for {filename}: {error}");
            old.to_string()
        }
    };
    let size = asset["fileSizeInByte"].as_i64().unwrap_or(0);
    if size == 0 {
        tracing::error!("Asset {id} missing exif info, skipping storage template migration");
        return Ok(());
    }
    let checksum = asset["checksum"].as_str().unwrap_or_default().to_owned();
    let result = async {
        storage_core::move_file(state, id, None, "original", old, &new, Some((size, &checksum))).await?;
        let sidecar = asset["files"]
            .as_array()
            .and_then(|f| f.iter().find(|f| f["isEdited"] != true))
            .and_then(|f| f["path"].as_str());
        if let Some(sidecar) = sidecar {
            storage_core::move_file(state, id, None, "sidecar", sidecar, &format!("{new}.xmp"), None).await?;
        }
        anyhow::Ok(())
    }
    .await;
    if let Err(error) = result {
        tracing::error!("Problem applying storage template {error:#} id={id} oldPath={old} newPath={new}");
    }
    Ok(())
}

/// `getForStorageTemplateJob`, hidden assets only for the motion part of a live photo.
async fn storage_asset(state: &AppState, id: &str, include_hidden: bool) -> anyhow::Result<Option<Value>> {
    let hidden = if include_hidden { "" } else { r#" and "asset"."visibility" != 'hidden'"# };
    let sql = format!(
        r#"select "asset"."id", "asset"."ownerId", "asset"."type", encode("asset"."checksum", 'hex') as "checksum", "asset"."originalPath", "asset"."isExternal", "asset"."visibility", "asset"."originalFileName", "asset"."livePhotoVideoId", "asset"."fileCreatedAt", "asset_exif"."timeZone", "asset_exif"."fileSizeInByte", "asset_exif"."make", "asset_exif"."model", "asset_exif"."lensModel", (select coalesce(json_agg(agg), '[]') from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'sidecar') as agg) as "files" from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" where "asset"."deletedAt" is null and "asset"."id" = $1::uuid{hidden}"#
    );
    Ok(db::rows(state, &sql, vec![id.to_owned()]).await?.into_iter().next())
}

fn template_of(config: &Value) -> Option<Template> {
    let storage = config.get("storageTemplate")?;
    (storage["enabled"] == true).then(|| Template::new(storage["template"].as_str().unwrap_or_default()))
}

/// `getLivePhotoMotionFilename`: the still's name with the motion part's extension.
fn motion_filename(still: &str, motion_path: &str) -> String {
    format!("{}{}", basename(still, &filename_extension(still)), filename_extension(motion_path))
}

async fn move_with_motion(
    state: &AppState,
    template: &Template,
    asset: &Value,
    storage_label: Option<&str>,
) -> anyhow::Result<bool> {
    let filename = asset["originalFileName"]
        .as_str()
        .filter(|n| !n.is_empty())
        .unwrap_or(asset["id"].as_str().unwrap_or_default())
        .to_string();
    move_asset(state, template, asset, storage_label, &filename, None).await?;
    if let Some(motion_id) = asset["livePhotoVideoId"].as_str() {
        let Some(motion) = storage_asset(state, motion_id, true).await? else {
            return Ok(false);
        };
        let name = motion_filename(&filename, motion["originalPath"].as_str().unwrap_or_default());
        move_asset(state, template, &motion, storage_label, &name, Some(asset)).await?;
    }
    Ok(true)
}

/// `StorageTemplateMigrationSingle`.
pub async fn migrate_single(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let config = db::config(&state).await?;
    let Some(template) = template_of(&config) else {
        return Ok(JobStatus::Skipped);
    };
    let id = data["id"].as_str().unwrap_or_default();
    let Some(asset) = storage_asset(&state, id, false).await? else {
        return Ok(JobStatus::Failed);
    };
    if !Path::new(asset["originalPath"].as_str().unwrap_or_default()).is_absolute() {
        return Ok(JobStatus::Skipped);
    }
    let users = db::rows(
        &state,
        r#"select "storageLabel" from "user" where "user"."id" = $1::uuid and "user"."deletedAt" is null"#,
        vec![asset["ownerId"].as_str().unwrap_or_default().to_owned()],
    )
    .await?;
    let label = users.first().and_then(|u| u["storageLabel"].as_str()).map(str::to_string);
    if !move_with_motion(&state, &template, &asset, label.as_deref()).await? {
        return Ok(JobStatus::Failed);
    }
    Ok(JobStatus::Success)
}

/// `StorageTemplateMigration`: every asset, then empty library folders removed.
pub async fn migrate_all(state: AppState, _data: Value) -> anyhow::Result<JobStatus> {
    tracing::info!("Starting storage template migration");
    let config = db::config(&state).await?;
    let Some(template) = template_of(&config) else {
        tracing::info!("Storage template migration disabled, skipping");
        return Ok(JobStatus::Skipped);
    };
    db::execute(
        &state,
        r#"delete from "move_history" where "move_history"."entityId" not in (select "id" from "asset" where "asset"."id" = "move_history"."entityId") and "move_history"."pathType" = 'original'"#,
        vec![],
    )
    .await?;
    let assets = db::rows(
        &state,
        r#"select "asset"."id", "asset"."ownerId", "asset"."type", encode("asset"."checksum", 'hex') as "checksum", "asset"."originalPath", "asset"."isExternal", "asset"."visibility", "asset"."originalFileName", "asset"."livePhotoVideoId", "asset"."fileCreatedAt", "asset_exif"."timeZone", "asset_exif"."fileSizeInByte", "asset_exif"."make", "asset_exif"."model", "asset_exif"."lensModel", (select coalesce(json_agg(agg), '[]') from (select "asset_file"."id", "asset_file"."path", "asset_file"."type", "asset_file"."isEdited" from "asset_file" where "asset_file"."assetId" = "asset"."id" and "asset_file"."type" = 'sidecar') as agg) as "files" from "asset" inner join "asset_exif" on "asset"."id" = "asset_exif"."assetId" where "asset"."deletedAt" is null and "asset"."visibility" != 'hidden'"#,
        vec![],
    )
    .await?;
    let users = db::rows(
        &state,
        r#"select "id", "storageLabel" from "user" where "user"."deletedAt" is null order by "createdAt" desc"#,
        vec![],
    )
    .await?;
    for asset in &assets {
        let label = users
            .iter()
            .find(|u| u["id"] == asset["ownerId"])
            .and_then(|u| u["storageLabel"].as_str())
            .map(str::to_string);
        move_with_motion(&state, &template, asset, label.as_deref()).await?;
    }
    tracing::debug!("Cleaning up empty directories...");
    let library = state.config.media_location.join("library");
    if library.exists() {
        storage_core::remove_empty_dirs(&library, false);
    }
    tracing::info!("Finished storage template migration");
    Ok(JobStatus::Success)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_like_sanitize_filename() {
        assert_eq!(sanitize("a/b:c*d?.jpg"), "abcd.jpg");
        assert_eq!(sanitize(".."), "");
        assert_eq!(sanitize("CON.txt"), "");
        assert_eq!(sanitize("trailing. . "), "trailing");
        assert_eq!(sanitize(&"é".repeat(200)).len(), 254);
    }

    #[test]
    fn sanitizes_exif_variables() {
        assert_eq!(sanitize("../../sibling"), "....sibling");
        assert_eq!(sanitize("a/b"), "ab");
        assert_eq!(sanitize("XF27mm F2.8"), "XF27mm F2.8");
    }

    #[test]
    fn keeps_paths_inside_the_library() {
        let root = Path::new("/data/library/user");
        let full = |template: &str| normalize(&root.join(template));
        assert!(inside(root, &full("2024/a")));
        assert!(!inside(root, &full("../a")));
        assert!(!inside(root, &full("../user2/a")));
        assert!(!inside(root, &full("")));
        assert!(!inside(Path::new("/data/library/u"), Path::new("/data/library/user/a")));
    }

    #[test]
    fn renders_with_handlebars_escaping() {
        let template = Template::new("{{y}}//{{album}}/{{filename}}");
        let mut data = Map::new();
        for (key, value) in [("y", "2021"), ("album", ""), ("filename", "a&b'c=d")] {
            data.insert(key.into(), json!(value));
        }
        assert_eq!(template.render(data).unwrap(), "2021/a&amp;b&#x27;c&#x3D;d");
        assert_eq!(motion_filename("IMG_1.HEIC", "/x/y.MOV"), "IMG_1.MOV");
    }
}
