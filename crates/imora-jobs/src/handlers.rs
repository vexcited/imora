//! the job handlers imora implements, by job name. a queue gets a worker once one of its jobs
//! has a handler here.

use std::{collections::HashMap, sync::LazyLock};

use super::{
    audit, classification, duplicates, faces, files, identity, memories, metadata, migration, ocr, pets, recognition,
    sidecar, smart_search, spatial, storage_template, suggestions, tags, thumbnails, transcode, trash, users,
    worker::{Handler, Handlers},
};

pub static HANDLERS: LazyLock<Handlers> =
    LazyLock::new(|| Handlers { jobs: jobs(), on_done: super::follow_up::on_done });

fn jobs() -> HashMap<&'static str, Handler> {
    let mut handlers: HashMap<&'static str, Handler> = HashMap::new();
    handlers.insert("AssetGenerateThumbnailsQueueAll", |state, data| Box::pin(thumbnails::queue_all(state, data)));
    handlers.insert("AssetGenerateThumbnails", |state, data| Box::pin(thumbnails::generate(state, data)));
    handlers.insert("AssetEditThumbnailGeneration", |state, data| Box::pin(thumbnails::edit(state, data)));
    handlers.insert("PersonGenerateThumbnail", |state, data| Box::pin(thumbnails::person(state, data)));
    handlers.insert("AssetExtractMetadataQueueAll", |state, data| Box::pin(metadata::queue_all(state, data)));
    handlers.insert("AssetExtractMetadata", |state, data| Box::pin(metadata::extract(state, data)));
    handlers.insert("SidecarQueueAll", |state, data| Box::pin(sidecar::queue_all(state, data)));
    handlers.insert("SidecarCheck", |state, data| Box::pin(sidecar::check(state, data)));
    handlers.insert("SidecarWrite", |state, data| Box::pin(sidecar::write(state, data)));
    handlers.insert("StorageTemplateMigration", |state, data| Box::pin(storage_template::migrate_all(state, data)));
    handlers.insert("StorageTemplateMigrationSingle", |state, data| {
        Box::pin(storage_template::migrate_single(state, data))
    });
    handlers.insert("FileMigrationQueueAll", |state, data| Box::pin(migration::queue_all(state, data)));
    handlers.insert("AssetFileMigration", |state, data| Box::pin(migration::asset(state, data)));
    handlers.insert("PersonFileMigration", |state, data| Box::pin(migration::person(state, data)));
    handlers.insert("SmartSearchQueueAll", |state, data| Box::pin(smart_search::queue_all(state, data)));
    handlers.insert("SmartSearch", |state, data| Box::pin(smart_search::encode(state, data)));
    handlers.insert("AssetDetectDuplicatesQueueAll", |state, data| Box::pin(duplicates::queue_all(state, data)));
    handlers.insert("AssetDetectDuplicates", |state, data| Box::pin(duplicates::detect(state, data)));
    handlers.insert("AssetDetectFacesQueueAll", |state, data| Box::pin(faces::detect_queue_all(state, data)));
    handlers.insert("AssetDetectFaces", |state, data| Box::pin(faces::detect(state, data)));
    handlers.insert("PersonCleanup", |state, data| Box::pin(faces::person_cleanup(state, data)));
    handlers.insert("FacialRecognitionQueueAll", |state, data| Box::pin(recognition::queue_all(state, data)));
    handlers.insert("FacialRecognition", |state, data| Box::pin(recognition::recognize(state, data)));
    handlers.insert("FaceIdentityMaintenanceAfterRecognition", |state, data| {
        Box::pin(recognition::maintenance(state, data))
    });
    handlers.insert("FaceIdentityBackfill", |state, data| Box::pin(identity::backfill(state, data)));
    handlers.insert("PersonSuggestionScanQueueAll", |state, data| Box::pin(suggestions::queue_all(state, data)));
    handlers.insert("PersonSuggestionScan", |state, data| Box::pin(suggestions::scan(state, data)));
    handlers
        .insert("SpacePersonSuggestionScanQueueAll", |state, data| Box::pin(suggestions::space_queue_all(state, data)));
    handlers.insert("SpacePersonSuggestionScan", |state, data| Box::pin(suggestions::space_scan(state, data)));
    handlers.insert("FaceSuggestionMaintenance", |state, data| Box::pin(suggestions::maintenance(state, data)));
    handlers.insert("SharedSpacePersonMetadataBackfill", |state, data| {
        Box::pin(suggestions::space_metadata_backfill(state, data))
    });
    handlers.insert("SharedSpaceFaceMatchFromBackfill", |state, data| {
        Box::pin(suggestions::space_face_match_from_backfill(state, data))
    });
    handlers.insert("VersionCheck", |state, data| Box::pin(super::version::check(state, data)));
    handlers.insert("OcrQueueAll", |state, data| Box::pin(ocr::queue_all(state, data)));
    handlers.insert("Ocr", |state, data| Box::pin(ocr::ocr(state, data)));
    handlers.insert("PetDetectionQueueAll", |state, data| Box::pin(pets::detect_queue_all(state, data)));
    handlers.insert("PetDetection", |state, data| Box::pin(pets::detect(state, data)));
    handlers.insert("PetRecognitionQueueAll", |state, data| Box::pin(pets::recognize_queue_all(state, data)));
    handlers.insert("PetRecognition", |state, data| Box::pin(pets::recognize(state, data)));
    handlers.insert("SpatialSceneQueueAll", |state, data| Box::pin(spatial::queue_all(state, data)));
    handlers.insert("SpatialScene", |state, data| Box::pin(spatial::process(state, data)));
    handlers.insert("AssetClassifyQueueAll", |state, data| Box::pin(classification::queue_all(state, data)));
    handlers.insert("AssetClassify", |state, data| Box::pin(classification::classify(state, data)));
    handlers.insert("AssetAnalyzeQualityQueueAll", |state, data| Box::pin(super::quality::queue_all(state, data)));
    handlers.insert("AssetAnalyzeQuality", |state, data| Box::pin(super::quality::analyze(state, data)));
    handlers.insert("AssetEncodeVideoQueueAll", |state, data| Box::pin(transcode::queue_all(state, data)));
    handlers.insert("AssetEncodeVideo", |state, data| Box::pin(transcode::encode(state, data)));
    handlers.insert("FileDelete", |state, data| Box::pin(files::delete(state, data)));
    handlers.insert("FaceRepairScan", |state, data| Box::pin(imora_people::face_repair::scan_job(state, data)));
    handlers.insert("HlsSessionCleanup", |state, data| Box::pin(imora_assets::hls::cleanup_job(state, data)));
    handlers.insert("SessionCleanup", |state, data| Box::pin(users::session_cleanup(state, data)));
    handlers.insert("UserSyncUsage", |state, data| Box::pin(users::sync_usage(state, data)));
    handlers.insert("TagCleanup", |state, data| Box::pin(tags::cleanup(state, data)));
    handlers.insert("AuthChallengeCleanup", |state, data| Box::pin(users::auth_challenge_cleanup(state, data)));
    handlers.insert("AssetEmptyTrash", |state, data| Box::pin(trash::empty(state, data)));
    handlers.insert("IntegrityUntrackedFilesQueueAll", |state, data| {
        Box::pin(imora_admin::integrity::untracked_queue_all(state, data))
    });
    handlers.insert("IntegrityUntrackedFiles", |state, data| Box::pin(imora_admin::integrity::untracked(state, data)));
    handlers.insert("IntegrityUntrackedRefresh", |state, data| {
        Box::pin(imora_admin::integrity::untracked_refresh(state, data))
    });
    handlers.insert("IntegrityMissingFilesQueueAll", |state, data| {
        Box::pin(imora_admin::integrity::missing_queue_all(state, data))
    });
    handlers.insert("IntegrityMissingFiles", |state, data| Box::pin(imora_admin::integrity::missing(state, data)));
    handlers.insert("IntegrityMissingFilesRefresh", |state, data| {
        Box::pin(imora_admin::integrity::missing_refresh(state, data))
    });
    handlers.insert("IntegrityChecksumFiles", |state, data| Box::pin(imora_admin::integrity::checksum(state, data)));
    handlers.insert("IntegrityChecksumFilesRefresh", |state, data| {
        Box::pin(imora_admin::integrity::checksum_refresh(state, data))
    });
    handlers
        .insert("IntegrityDeleteReportType", |state, data| Box::pin(imora_admin::integrity::delete_type(state, data)));
    handlers
        .insert("IntegrityDeleteReports", |state, data| Box::pin(imora_admin::integrity::delete_reports(state, data)));
    handlers.insert("UserDeleteCheck", |state, data| Box::pin(users::check(state, data)));
    handlers.insert("UserDelete", |state, data| Box::pin(users::delete(state, data)));
    handlers.insert("MemoryGenerate", |state, data| Box::pin(memories::generate(state, data)));
    handlers.insert("MemoryCleanup", |state, data| Box::pin(memories::cleanup(state, data)));
    handlers.insert("AuditTableCleanup", |state, data| Box::pin(audit::cleanup(state, data)));
    handlers.insert("AssetDeleteCheck", |state, data| Box::pin(trash::check(state, data)));
    handlers.insert("AssetDelete", |state, data| Box::pin(trash::delete(state, data)));
    handlers.insert("NotifyAlbumInvite", |state, data| {
        Box::pin(imora_sharing::notifications::notify_album_invite(state, data))
    });
    handlers.insert("NotifyAlbumUpdate", |state, data| {
        Box::pin(imora_sharing::notifications::notify_album_update(state, data))
    });
    handlers.insert("NotifyUserSignup", |state, data| {
        Box::pin(imora_sharing::notifications::notify_user_signup(state, data))
    });
    handlers.insert("SendMail", |state, data| Box::pin(imora_sharing::notifications::send_mail_job(state, data)));
    handlers.insert("NotificationsCleanup", |state, data| Box::pin(imora_sharing::notifications::cleanup(state, data)));
    handlers
}
