use std::{ops::Deref, sync::Arc};

use crate::{auth::oauth::OAuthClient, config::Config};

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub db: toasty::Db,
    pub config: Config,
    pub oauth: OAuthClient,
}

impl AppState {
    pub fn new(db: toasty::Db, config: Config) -> Self {
        Self(Arc::new(Inner { db, config, oauth: OAuthClient::default() }))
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
