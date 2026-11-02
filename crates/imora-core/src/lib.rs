//! the vocabulary every imora crate shares: configuration, errors, the database models and raw sql,
//! request extraction and validation like gallery's dtos, authentication and access checks, the
//! system config, the job queues and worker loop, the socket, and [`state::AppState`] holding them.

pub mod access;
pub mod asset_json;
pub mod asset_response;
pub mod auth;
pub mod config;
pub mod db;
pub mod dto;
pub mod error;
pub mod favorites;
pub mod http;
pub mod jobs;
pub mod maintenance;
pub mod ml;
pub mod passkeys;
pub mod person_sidecar;
pub mod preferences;
pub mod smtp;
pub mod socket;
pub mod spaces;
pub mod stacks;
pub mod state;
pub mod storage;
pub mod system_config;
pub mod text;
pub mod transform;
pub mod users;
