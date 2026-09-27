use std::{ops::Deref, sync::Arc};

use axum::http::{HeaderName, HeaderValue};

use crate::{
    auth::oauth::OAuthClient, config::Config, http::middleware::helmet_headers, jobs::Jobs, notifications::Notifier,
    search::ml::MachineLearning, socket::Socket,
};

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub db: toasty::Db,
    pub config: Config,
    pub oauth: OAuthClient,
    pub helmet: Vec<(HeaderName, HeaderValue)>,
    pub notifier: Notifier,
    pub machine_learning: MachineLearning,
    pub socket: Socket,
    pub jobs: Jobs,
}

impl AppState {
    pub fn new(db: toasty::Db, config: Config) -> Self {
        let helmet = helmet_headers(config.helmet.as_ref());
        let socket = Socket::new(config.redis.clone());
        let jobs = Jobs::new(config.jobs, config.redis.clone());
        Self(Arc::new(Inner {
            db,
            config,
            oauth: OAuthClient::default(),
            helmet,
            notifier: Notifier::default(),
            machine_learning: MachineLearning::default(),
            socket,
            jobs,
        }))
    }

    /// a database handle for a request, cloning only shares the pool.
    pub fn db(&self) -> toasty::Db {
        self.db.clone()
    }
}

impl Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}
