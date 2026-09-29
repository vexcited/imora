use std::{ops::Deref, sync::Arc};

use axum::http::{HeaderName, HeaderValue};

use crate::{
    auth::oauth::OAuthClient, config::Config, http::middleware::helmet_headers, jobs::Jobs, ml::MachineLearning,
    socket::Socket,
};

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub db: crate::db::Db,
    pub config: Config,
    pub oauth: OAuthClient,
    pub helmet: Vec<(HeaderName, HeaderValue)>,
    pub machine_learning: MachineLearning,
    pub socket: Socket,
    pub jobs: Jobs,
    /// set while the server runs in maintenance mode.
    pub maintenance: Option<Arc<crate::maintenance::Worker>>,
}

impl AppState {
    pub fn new(
        db: crate::db::Db,
        config: Config,
        maintenance: Option<Arc<crate::maintenance::Worker>>,
    ) -> anyhow::Result<Self> {
        let helmet = helmet_headers(config.helmet.as_ref());
        let socket = Socket::new(config.redis.clone());
        let jobs = Jobs::new(config.workers.microservices, config.redis.clone())?;
        Ok(Self(Arc::new(Inner {
            db,
            config,
            oauth: OAuthClient::default(),
            helmet,
            machine_learning: MachineLearning::default(),
            socket,
            jobs,
            maintenance,
        })))
    }

    /// a database handle for a request, cloning only shares the pool.
    pub fn db(&self) -> crate::db::Db {
        self.db.clone()
    }
}

impl Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}
