//! the http api, routed like gallery's: every `/api` route, the root routes gallery serves beside it,
//! and the web app.

mod activities;
mod admin_users;
mod albums;
mod api_keys;
mod app_auth;
mod asset_files;
pub(crate) mod assets;
mod auth;
mod cleanup;
mod cluster_groups;
mod config;
mod download;
mod duplicates;
mod face_repair;
mod faces;
mod integrity;
pub mod maintenance;
mod map;
mod memories;
mod notifications;
mod oauth;
mod passkeys;
mod people;
mod queues;
mod root;
mod search;
mod server;
mod sessions;
mod shared_links;
mod stacks;
mod storage_migration;
mod sync;
mod system_config;
pub(crate) mod system_metadata;
mod timeline;
mod trash;
mod users;

pub mod web;
use axum::{
    Router,
    extract::{MatchedPath, Request},
    http::{Method, StatusCode},
    middleware::{Next, from_fn},
    response::{IntoResponse, Response},
};
use serde_json::json;

pub use oauth::encode_url;
pub use root::router as root;

use imora_core::{error::RouteError, http::middleware, state::AppState};

pub fn api() -> Router<AppState> {
    Router::new()
        .nest("/auth", auth::router())
        .nest("/auth/app", app_auth::router())
        .nest("/oauth", oauth::router())
        .nest("/server", server::router())
        .nest("/users", users::router())
        .nest("/sessions", sessions::router())
        .nest("/api-keys", api_keys::router())
        .nest("/passkeys", passkeys::router())
        .nest("/timeline", timeline::router())
        .nest("/assets", assets::router())
        .nest("/admin/face-repair", face_repair::router())
        .nest("/albums", albums::router())
        .nest("/activities", activities::router())
        .nest("/shared-links", shared_links::router())
        .nest("/download", download::router())
        .nest("/trash", trash::router())
        .nest("/stacks", stacks::router())
        .nest("/duplicates", duplicates::router())
        .nest("/cleanup", cleanup::router())
        .nest("/asset-files", asset_files::router())
        .nest("/people", people::router())
        .nest("/cluster-groups", cluster_groups::router())
        .nest("/faces", faces::router())
        .nest("/search", search::router())
        .nest("/memories", memories::router())
        .nest("/admin/users", admin_users::router())
        .nest("/admin/integrity", integrity::router())
        .nest("/admin/maintenance", maintenance::router())
        .nest("/admin/notifications", notifications::admin_router())
        .nest("/notifications", notifications::router())
        .nest("/system-config", system_config::router())
        .nest("/admin/config", config::admin_config())
        .nest("/config", config::user_config())
        .nest("/public/config", config::public_config())
        .nest("/admin/auth", config::admin_auth())
        .nest("/classification", config::classification())
        .nest("/sync", sync::router())
        .nest("/system-metadata", system_metadata::router())
        .nest("/queues", queues::queues())
        .nest("/storage-migration", storage_migration::router())
        .nest("/jobs", queues::jobs())
        .merge(map::router())
        // a panic in a handler is an unexpected error, answered like gallery's `Failed to <handler>`.
        .route_layer(tower_http::catch_panic::CatchPanicLayer::custom(|_| {
            axum::response::IntoResponse::into_response(imora_core::error::ApiError::internal("handler panicked"))
        }))
        .route_layer(from_fn(route_errors))
        .method_not_allowed_fallback(middleware::not_found)
        .fallback(middleware::not_found)
}

/// turns unexpected handler errors into gallery's `Failed to <handler>` message.
pub async fn route_errors(matched: Option<MatchedPath>, request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let response = next.run(request).await;

    if response.extensions().get::<RouteError>().is_none() {
        return response;
    }

    let name = matched.and_then(|path| handler_name(&method, path.as_str()));
    let message = match name {
        Some(name) => middleware::failed_message(name),
        None => "Internal server error".into(),
    };

    (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({ "message": message }))).into_response()
}

/// the gallery controller method behind each route, which names unexpected errors.
pub fn handler_name(method: &Method, path: &str) -> Option<&'static str> {
    let path = path.strip_prefix("/api").unwrap_or(path).trim_end_matches('/');
    let name = match (method.as_str(), path) {
        ("GET", "/.well-known/imora") => "getImoraWellKnown",
        ("GET", "/.well-known/webauthn") => "getWebAuthnWellKnown",
        ("GET", "/custom.css") => "getCustomCss",
        ("GET", "/queues") => "getQueues",
        ("GET", p) if p.starts_with("/queues/") && p.ends_with("/jobs") => "getQueueJobs",
        ("DELETE", p) if p.starts_with("/queues/") && p.ends_with("/jobs") => "emptyQueue",
        ("GET", p) if p.starts_with("/queues/") => "getQueue",
        ("PUT", p) if p.starts_with("/queues/") => "updateQueue",
        ("GET", "/jobs") => "getQueuesLegacy",
        ("POST", "/jobs") => "createJob",
        ("PUT", p) if p.starts_with("/jobs/") => "runQueueCommandLegacy",
        ("POST", "/auth/login") => "login",
        ("POST", "/auth/admin-sign-up") => "signUpAdmin",
        ("POST", "/auth/validateToken") => "validateAccessToken",
        ("POST", "/auth/change-password") => "changePassword",
        ("POST", "/auth/logout") => "logout",
        ("GET", "/auth/status") => "getAuthStatus",
        ("POST", "/auth/pin-code") => "setupPinCode",
        ("PUT", "/auth/pin-code") => "changePinCode",
        ("DELETE", "/auth/pin-code") => "resetPinCode",
        ("POST", "/auth/session/unlock") => "unlockAuthSession",
        ("POST", "/auth/session/lock") => "lockAuthSession",
        ("POST", "/auth/app/code") => "createAppLoginCode",
        ("POST", "/auth/app/token") => "exchangeAppLoginCode",
        ("GET", "/oauth/mobile-redirect") => "redirectOAuthToMobile",
        ("POST", "/oauth/authorize") => "startOAuth",
        ("POST", "/oauth/callback") => "finishOAuth",
        ("POST", "/oauth/link") => "linkOAuthAccount",
        ("POST", "/oauth/unlink") => "unlinkOAuthAccount",
        ("POST", "/oauth/backchannel-logout") => "logoutOAuth",
        ("GET", "/server/about") => "getAboutInfo",
        ("GET", "/server/statistics") => "getServerStatistics",
        ("GET", "/server/storage") => "getStorage",
        ("GET", "/storage-migration/estimate") => "getEstimate",
        ("POST", "/storage-migration/start") => "start",
        ("GET", "/storage-migration/status") => "getStatus",
        ("POST", p) if p.starts_with("/storage-migration/rollback/") => "rollback",
        ("GET", "/users/me/calendar-heatmap") => "getMyCalendarHeatmap",
        ("GET", p) if p.starts_with("/admin/users/") && p.ends_with("/calendar-heatmap") => {
            "getUserCalendarHeatmapAdmin"
        }
        ("GET", "/server/ping") => "pingServer",
        ("GET", "/server/version") => "getServerVersion",
        ("GET", "/server/version-history") => "getVersionHistory",
        ("GET", "/server/version-check") => "getVersionCheck",
        ("GET", "/server/features") => "getServerFeatures",
        ("GET", "/server/config") => "getServerConfig",
        ("GET", "/users/me") => "getMyUser",
        ("GET", "/users/{id}") => "getUser",
        ("POST", "/admin/maintenance") => "setMaintenanceMode",
        ("POST", "/admin/maintenance/login") => "maintenanceLogin",
        ("GET", "/admin/maintenance/status") => "getMaintenanceStatus",
        ("GET", "/admin/maintenance/detect-install") => "detectPriorInstall",
        ("GET", "/admin/integrity/summary") => "getIntegrityReportSummary",
        ("GET", "/admin/integrity/report") => "getIntegrityReport",
        ("GET", "/admin/integrity/report/{id}/file") => "getIntegrityReportFile",
        ("DELETE", "/admin/integrity/report/{id}") => "deleteIntegrityReport",
        ("GET", "/admin/integrity/report/{type}/csv") => "getIntegrityReportCsv",
        ("GET", "/users/{id}/profile-image") => "getProfileImage",
        ("POST", "/users/profile-image") => "createProfileImage",
        ("DELETE", "/users/profile-image") => "deleteProfileImage",
        ("POST", "/assets") => "uploadAsset",
        ("POST", "/assets/bulk-upload-check") => "checkBulkUpload",
        ("GET", "/server/media-types") => "getSupportedMediaTypes",
        ("POST", "/sessions") => "createSession",
        ("GET", "/sessions") => "getSessions",
        ("DELETE", "/sessions") => "deleteAllSessions",
        ("PUT", "/sessions/{id}") => "updateSession",
        ("PATCH", "/sessions/{id}") => "updateSessionV3",
        ("DELETE", "/sessions/{id}") => "deleteSession",
        ("POST", "/sessions/{id}/lock") => "lockSession",
        ("POST", "/api-keys") => "createApiKey",
        ("GET", "/api-keys") => "getApiKeys",
        ("GET", "/api-keys/me") => "getMyApiKey",
        ("GET", "/api-keys/{id}") => "getApiKey",
        ("PUT", "/api-keys/{id}") => "updateApiKey",
        ("PATCH", "/api-keys/{id}") => "updateApiKeyV3",
        ("POST", "/api-keys/{id}/rotate") => "rotateApiKey",
        ("DELETE", "/api-keys/{id}") => "deleteApiKey",
        ("POST", "/passkeys/registration/start") => "startRegistration",
        ("POST", "/passkeys/registration/finish") => "finishRegistration",
        ("POST", "/passkeys/authentication/start") => "startAuthentication",
        ("POST", "/passkeys/authentication/finish") => "finishAuthentication",
        ("GET", "/passkeys") => "searchPasskeys",
        ("GET", "/passkeys/{id}") => "getPasskey",
        ("PATCH", "/passkeys/{id}") => "updatePasskey",
        ("DELETE", "/passkeys/{id}") => "deletePasskey",
        ("GET", "/timeline/buckets") => "getTimeBuckets",
        ("GET", "/timeline/bucket") => "getTimeBucket",
        ("GET", "/timeline/bucket-covers") => "getTimeBucketCovers",
        ("GET", "/assets/{id}/thumbnail") => "viewAsset",
        ("GET", "/albums") => "getAllAlbums",
        ("POST", "/albums") => "createAlbum",
        ("GET", "/albums/statistics") => "getAlbumStatistics",
        ("GET", "/albums/names") => "getAlbumNames",
        ("PUT", "/albums/assets") => "addAssetsToAlbums",
        ("GET", "/albums/{id}") => "getAlbumInfo",
        ("PATCH", "/albums/{id}") => "updateAlbumInfo",
        ("DELETE", "/albums/{id}") => "deleteAlbum",
        ("GET", "/albums/{id}/map-markers") => "getAlbumMapMarkers",
        ("PUT", "/albums/{id}/assets") => "addAssetsToAlbum",
        ("DELETE", "/albums/{id}/assets") => "removeAssetFromAlbum",
        ("PUT", "/albums/{id}/users") => "addUsersToAlbum",
        ("PUT", "/albums/{id}/user/{userId}") => "updateAlbumUser",
        ("DELETE", "/albums/{id}/user/{userId}") => "removeUserFromAlbum",
        ("GET", "/activities") => "getActivities",
        ("POST", "/activities") => "createActivity",
        ("GET", "/activities/statistics") => "getActivityStatistics",
        ("DELETE", "/activities/{id}") => "deleteActivity",
        ("GET", "/users") => "searchUsers",
        ("GET", "/assets/{id}/original") => "downloadAsset",
        ("GET", "/assets/{id}") => "getAssetInfo",
        ("PUT", "/assets/{id}") => "updateAsset",
        ("PATCH", "/assets/{id}") => "updateAssetV3",
        ("PUT", "/assets") => "updateAssets",
        ("PATCH", "/assets") => "updateAssetsV3",
        ("DELETE", "/assets") => "deleteAssets",
        ("GET", "/assets/{id}/ocr") => "getAssetOcr",
        ("GET", "/assets/{id}/depth") => "viewAssetDepth",
        ("GET", "/assets/{id}/video/playback") => "playAssetVideo",
        ("POST", "/admin/face-repair") => "runFaceRepair",
        ("POST", "/admin/face-repair/scan") => "triggerScan",
        ("GET", "/admin/face-repair/scan/latest") => "getLatestScan",
        ("GET", "/admin/face-repair/scan/defaults") => "getFaceRepairScanDefaults",
        ("GET", "/admin/face-repair/scan/person/{personId}") => "getFaceRepairPersonFaces",
        ("POST", "/admin/face-repair/scan/person/{personId}/cluster-faces") => "getFaceRepairClusterFaces",
        ("GET", "/admin/face-repair/person/{personId}") => "getFaceRepairPersonMetadata",
        ("POST", "/admin/face-repair/resolve") => "resolveFaces",
        ("POST", "/admin/face-repair/decline") => "declineFaceRepair",
        ("GET", "/admin/face-repair/decline") => "getFaceRepairDeclines",
        ("DELETE", "/admin/face-repair/decline") => "removeFaceRepairDeclines",
        ("GET", "/admin/face-repair/resolutions") => "getFaceRepairResolutions",
        ("POST", "/admin/face-repair/resolutions/remove") => "removeFaceRepairResolutions",
        ("POST", "/admin/face-repair/unconfirm") => "unconfirmFaceRepairFaces",
        ("GET", "/admin/face-repair/owner/{ownerId}/people") => "getFaceRepairOwnerPeople",
        ("POST", "/admin/face-repair/owner/{ownerId}/people") => "createFaceRepairOwnerPerson",
        ("GET", "/admin/face-repair/faces/{assetFaceId}/thumbnail") => "getFaceRepairFaceThumbnail",
        ("GET", "/admin/face-repair/faces/{assetFaceId}/preview") => "getFaceRepairFacePreview",
        ("GET", "/assets/{id}/video/stream/main.m3u8") => "getMainPlaylist",
        ("GET", "/assets/{id}/video/stream/{sessionId}/{variantIndex}/playlist.m3u8") => "getMediaPlaylist",
        ("GET", "/assets/{id}/video/stream/{sessionId}/{variantIndex}/{filename}") => "getSegment",
        ("DELETE", "/assets/{id}/video/stream/{sessionId}") => "endSession",
        ("DELETE", "/assets/{id}/video/stream/main.m3u8") => "endSession",
        ("POST", "/trash/empty") => "emptyTrash",
        ("POST", "/trash/restore") => "restoreTrash",
        ("POST", "/trash/restore/assets") => "restoreAssets",
        ("GET", "/stacks") => "searchStacks",
        ("GET", "/map/markers") => "getMapMarkers",
        ("GET", "/duplicates") => "getAssetDuplicates",
        ("GET", "/asset-files") => "searchAssetFiles",
        ("POST", "/assets/jobs") => "runAssetJobs",
        ("GET", "/assets/{id}/edits") => "getAssetEdits",
        ("PUT", "/assets/{id}/edits") => "editAsset",
        ("DELETE", "/assets/{id}/edits") => "removeAssetEdits",
        ("GET", "/assets/{id}/trim") => "getAssetTrim",
        ("PUT", "/assets/{id}/trim") => "updateAssetTrim",
        ("DELETE", "/assets/{id}/trim") => "removeAssetTrim",
        ("PUT", "/assets/favorites") => "updateAssetFavorites",
        ("PUT", "/assets/copy") => "copyAsset",
        ("PUT", "/assets/metadata") => "updateBulkAssetMetadata",
        ("DELETE", "/assets/metadata") => "deleteBulkAssetMetadata",
        ("GET", "/assets/{id}/metadata") => "getAssetMetadata",
        ("PUT", "/assets/{id}/metadata") => "updateAssetMetadata",
        ("GET", "/assets/{id}/metadata/{key}") => "getAssetMetadataByKey",
        ("DELETE", "/assets/{id}/metadata/{key}") => "deleteAssetMetadata",
        ("GET", "/asset-files/{id}") => "getAssetFile",
        ("DELETE", "/asset-files/{id}") => "deleteAssetFile",
        ("GET", "/asset-files/{id}/download") => "downloadAssetFile",
        ("DELETE", "/duplicates") => "deleteDuplicates",
        ("DELETE", "/duplicates/{id}") => "deleteDuplicate",
        ("POST", "/duplicates/resolve") => "resolveDuplicates",
        ("GET", "/map/reverse-geocode") => "reverseGeocode",
        ("GET", "/gallery/map/markers") => "getFilteredMapMarkers",
        ("GET", "/server/ml-health") => "getMlHealth",
        ("POST", "/stacks") => "createStack",
        ("DELETE", "/stacks") => "deleteStacks",
        ("GET", "/stacks/{id}") => "getStack",
        ("PUT", "/stacks/{id}") => "updateStack",
        ("PATCH", "/stacks/{id}") => "updateStackV3",
        ("DELETE", "/stacks/{id}") => "deleteStack",
        ("DELETE", "/stacks/{id}/assets/{assetId}") => "removeAssetFromStack",
        ("GET", "/people/{id}/thumbnail") => "getPersonThumbnail",
        ("GET", "/people") => "getAllPeople",
        ("POST", "/people") => "createPerson",
        ("PUT", "/people") => "updatePeople",
        ("DELETE", "/people") => "deletePeople",
        ("POST", "/people/same-person") => "mergeScopedPeople",
        ("POST", "/people/detach-profile") => "detachScopedPerson",
        ("GET", "/people/statistics") => "getPeopleStatistics",
        ("GET", "/people/face-statistics") => "getPeopleFaceStatistics",
        ("POST", "/people/merge") => "mergePeople",
        ("GET", "/people/users") => "getUsersForPeople",
        ("PUT", "/people/users") => "upsertPeopleUsers",
        ("DELETE", "/people/users") => "removeUsersFromPeople",
        ("GET", "/cluster-groups/requests") => "getClusterGroupRequests",
        ("POST", "/cluster-groups/requests/{id}/accept") => "acceptClusterGroupRequest",
        ("DELETE", "/cluster-groups/requests/{id}") => "deleteClusterGroupRequest",
        ("GET", "/cluster-groups/{id}/requests") => "getClusterGroupRequestsForGroup",
        ("PUT", "/cluster-groups/{id}/requests") => "createClusterGroupRequest",
        ("GET", "/cluster-groups/{id}/users") => "getClusterGroupUsers",
        ("POST", "/cluster-groups/{id}/regenerate-people") => "clusterGroupRegeneratePeople",
        ("POST", "/cluster-groups/{id}/leave") => "leaveClusterGroup",
        ("GET", "/people/{id}") => "getPerson",
        ("PUT", "/people/{id}") => "updatePerson",
        ("PATCH", "/people/{id}") => "updatePersonV3",
        ("DELETE", "/people/{id}") => "deletePerson",
        ("GET", "/people/{id}/faces") => "getPersonFaces",
        ("GET", "/people/{id}/faces/{faceId}/thumbnail") => "getPersonFaceThumbnail",
        ("PUT", "/people/{id}/representative-face") => "updateRepresentativeFace",
        ("GET", "/people/{id}/statistics") => "getPersonStatistics",
        ("PUT", "/people/{id}/reassign") => "reassignFaces",
        ("POST", "/people/{id}/merge") => "mergePersonLegacy",
        ("GET", "/people/{id}/face-suggestions") => "getPersonFaceSuggestions",
        ("POST", "/people/{id}/face-suggestions/{assetFaceId}/confirm") => "confirmPersonFaceSuggestion",
        ("POST", "/people/{id}/face-suggestions/{assetFaceId}/reject") => "rejectPersonFaceSuggestion",
        ("POST", "/people/{id}/face-suggestions/{assetFaceId}/ignore") => "ignorePersonFaceSuggestion",
        ("POST", "/people/{id}/face-suggestions/{assetFaceId}/dismiss") => "dismissPersonFaceSuggestion",
        ("POST", "/faces") => "createFace",
        ("GET", "/faces") => "getFaces",
        ("PUT", "/faces/{id}") => "reassignFacesById",
        ("DELETE", "/faces/{id}") => "deleteFace",
        ("POST", "/search/metadata") => "searchAssets",
        ("POST", "/search/statistics") => "searchAssetStatistics",
        ("POST", "/search/random") => "searchRandom",
        ("POST", "/search/large-assets") => "searchLargeAssets",
        ("POST", "/search/smart") => "searchSmart",
        ("POST", "/search/smart/facets") => "searchSmartFacets",
        ("POST", "/search/options") => "getSearchOptions",
        ("GET", "/search/explore") => "getExploreData",
        ("GET", "/search/person") => "searchPerson",
        ("GET", "/search/places") => "searchPlaces",
        ("GET", "/search/cities") => "getAssetsByCity",
        ("GET", "/search/suggestions") => "getSearchSuggestions",
        ("GET", "/search/suggestions/tags") => "getTagSuggestions",
        ("GET", "/search/suggestions/filters") => "getFilterSuggestions",
        ("GET", "/shared-links") => "getAllSharedLinks",
        ("POST", "/shared-links") => "createSharedLink",
        ("POST", "/shared-links/login") => "sharedLinkLogin",
        ("GET", "/shared-links/me") => "getMySharedLink",
        ("GET", "/shared-links/{id}") => "getSharedLinkById",
        ("PATCH", "/shared-links/{id}") => "updateSharedLink",
        ("DELETE", "/shared-links/{id}") => "removeSharedLink",
        ("PUT", "/shared-links/{id}/assets") => "addSharedLinkAssets",
        ("DELETE", "/shared-links/{id}/assets") => "removeSharedLinkAssets",
        ("PUT", "/users/me") => "updateMyUser",
        ("PATCH", "/users/me") => "updateMyUserV3",
        ("GET", "/users/me/preferences") => "getMyPreferences",
        ("PUT", "/users/me/preferences") => "updateMyPreferences",
        ("PATCH", "/users/me/preferences") => "updateMyPreferencesV3",
        ("GET", "/assets/statistics") => "getAssetStatistics",
        ("GET", "/admin/users") => "searchUsersAdmin",
        ("POST", "/admin/users") => "createUserAdmin",
        ("GET", "/admin/users/{id}") => "getUserAdmin",
        ("PUT", "/admin/users/{id}") => "updateUserAdmin",
        ("PATCH", "/admin/users/{id}") => "updateUserAdminV3",
        ("DELETE", "/admin/users/{id}") => "deleteUserAdmin",
        ("GET", "/admin/users/{id}/sessions") => "getUserSessionsAdmin",
        ("GET", "/admin/users/{id}/statistics") => "getUserStatisticsAdmin",
        ("GET", "/admin/users/{id}/preferences") => "getUserPreferencesAdmin",
        ("PUT", "/admin/users/{id}/preferences") => "updateUserPreferencesAdmin",
        ("PATCH", "/admin/users/{id}/preferences") => "updateUserPreferencesAdminV3",
        ("POST", "/admin/users/{id}/restore") => "restoreUserAdmin",
        ("GET", "/admin/users/{id}/library-manifest") => "getLibraryManifest",
        ("GET", "/system-config") => "getConfig",
        ("GET", "/system-config/defaults") => "getConfigDefaults",
        ("PUT", "/system-config") => "updateConfig",
        ("GET", "/admin/config") => "getAdminConfig",
        ("GET", "/admin/config/defaults") => "getAdminConfigDefaults",
        ("PUT", "/admin/config") => "updateAdminConfig",
        ("GET", "/config") => "getUserConfig",
        ("GET", "/config/defaults") => "getUserConfigDefaults",
        ("GET", "/public/config") => "getPublicConfig",
        ("GET", "/public/config/defaults") => "getPublicConfigDefaults",
        ("POST", "/admin/auth/unlink-all") => "unlinkAllOAuthAccountsAdmin",
        ("POST", "/classification/scan") => "scanClassification",
        ("GET", "/cleanup/queues/{queue}/count") => "getCleanupQueueCount",
        ("GET", "/cleanup/trash") => "getCleanupTrash",
        ("GET", "/cleanup/calendar") => "getCleanupCalendar",
        ("GET", "/cleanup/rewind/{monthDay}") => "getCleanupRewindYears",
        ("GET", "/cleanup/rewind/{monthDay}/{year}") => "getCleanupRewindAssets",
        ("GET", "/cleanup/queues/{queue}") => "getCleanupQueue",
        ("POST", "/cleanup/commit") => "commitCleanup",
        ("DELETE", "/cleanup/decisions") => "deleteCleanupDecisions",
        ("POST", "/cleanup/in-spaces") => "getCleanupAssetsInSpaces",
        ("POST", "/sync/stream") => "getSyncStream",
        ("GET", "/sync/ack") => "getSyncAck",
        ("POST", "/sync/ack") => "sendSyncAck",
        ("DELETE", "/sync/ack") => "deleteSyncAck",
        ("GET", "/system-metadata/admin-onboarding") => "getAdminOnboarding",
        ("POST", "/system-metadata/admin-onboarding") => "updateAdminOnboarding",
        ("GET", "/system-metadata/reverse-geocoding-state") => "getReverseGeocodingState",
        ("GET", "/system-metadata/version-check-state") => "getVersionCheckState",
        ("GET", "/system-config/storage-template-options") => "getStorageTemplateOptions",
        ("GET", "/system-config/machine-learning-servers") => "getMachineLearningServers",
        ("GET", "/users/me/onboarding") => "getUserOnboarding",
        ("PUT", "/users/me/onboarding") => "setUserOnboarding",
        ("DELETE", "/users/me/onboarding") => "deleteUserOnboarding",
        ("GET", "/notifications") => "getNotifications",
        ("PUT", "/notifications") => "updateNotifications",
        ("DELETE", "/notifications") => "deleteNotifications",
        ("GET", "/notifications/{id}") => "getNotification",
        ("PUT", "/notifications/{id}") => "updateNotification",
        ("DELETE", "/notifications/{id}") => "deleteNotification",
        ("POST", "/admin/notifications") => "createNotification",
        ("POST", "/admin/notifications/test-email") => "sendTestEmailAdmin",
        ("POST", "/admin/notifications/templates/{name}") => "getNotificationTemplateAdmin",
        ("GET", "/memories") => "searchMemories",
        ("POST", "/memories") => "createMemory",
        ("GET", "/memories/statistics") => "memoriesStatistics",
        ("GET", "/memories/{id}") => "getMemory",
        ("PUT", "/memories/{id}") => "updateMemory",
        ("PATCH", "/memories/{id}") => "updateMemoryV3",
        ("DELETE", "/memories/{id}") => "deleteMemory",
        ("PUT", "/memories/{id}/assets") => "addMemoryAssets",
        ("DELETE", "/memories/{id}/assets") => "removeMemoryAssets",
        ("POST", "/download/info") => "getDownloadInfo",
        ("POST", "/download/archive") => "downloadArchive",
        _ => return None,
    };
    Some(name)
}
