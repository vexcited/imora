//! gallery's job handlers, and the jobs they hand over to when they finish. the queues, job options
//! and worker loop they run under are [`imora_core::jobs`].

mod classification;
pub mod config_events;
mod duplicates;
mod faces;
mod files;
mod follow_up;
pub mod handlers;
mod identity;
mod memories;
pub(crate) mod metadata;
mod migration;
pub mod nightly;
mod ocr;
mod pets;
pub mod recognition;
mod sidecar;
mod smart_search;
pub mod storage_template;
mod suggestions;
mod tags;
pub mod thumbnails;
mod transcode;
mod trash;
mod users;
pub mod version;

pub use imora_core::jobs::{JobItem, db, queues, worker};
pub use smart_search::refresh as refresh_smart_search;
