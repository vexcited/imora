//! the connection pool and the one trait every query runs through: [`Db`] checks a connection out
//! of the pool for each statement, [`Tx`] keeps one for a transaction. statements are prepared once
//! per connection and cached, so a query costs one round trip after its first run.

use std::fmt;

use deadpool_postgres::{Manager, ManagerConfig, Object, Pool, PoolError, RecyclingMethod};
use futures_util::future::BoxFuture;
use tokio_postgres::{NoTls, Row, types::ToSql, types::Type};

/// how many distinct statements a connection keeps prepared before it starts over. queries are
/// built from a bounded set of shapes, this only guards against one that inlines values.
const STATEMENT_CACHE_LIMIT: usize = 4096;

/// a parameter as tokio-postgres takes it.
pub type Param<'a> = &'a (dyn ToSql + Sync);

#[derive(Debug)]
pub enum DbError {
    /// a row the caller expected is not there.
    NotFound(&'static str),
    Pool(PoolError),
    Postgres(tokio_postgres::Error),
}

impl fmt::Display for DbError {
    /// postgres's own message, which names the constraint a statement broke, as callers match on it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::NotFound(what) => write!(f, "{what} not found"),
            DbError::Pool(error) => write!(f, "database pool: {error}"),
            DbError::Postgres(error) => match error.as_db_error() {
                Some(db) => {
                    write!(f, "{}: {}", db.severity(), db.message())?;
                    if let Some(detail) = db.detail() {
                        write!(f, " ({detail})")?;
                    }
                    if let Some(constraint) = db.constraint() {
                        write!(f, " [constraint {constraint}]")?;
                    }
                    Ok(())
                }
                None => write!(f, "{error}"),
            },
        }
    }
}

impl std::error::Error for DbError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DbError::NotFound(_) => None,
            DbError::Pool(error) => Some(error),
            DbError::Postgres(error) => Some(error),
        }
    }
}

impl From<PoolError> for DbError {
    fn from(error: PoolError) -> Self {
        DbError::Pool(error)
    }
}

impl From<tokio_postgres::Error> for DbError {
    fn from(error: tokio_postgres::Error) -> Self {
        DbError::Postgres(error)
    }
}

/// something statements run on: the pool, or one connection inside a transaction.
pub trait Executor: Send {
    /// runs `sql` with `params`. `types` fixes the parameters' types, empty lets postgres infer them.
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        types: &'a [Type],
        params: &'a [Param<'a>],
    ) -> BoxFuture<'a, Result<Vec<Row>, DbError>>;
}

async fn run(
    client: &deadpool_postgres::Client,
    sql: &str,
    types: &[Type],
    params: &[Param<'_>],
) -> Result<Vec<Row>, DbError> {
    if client.statement_cache.size() >= STATEMENT_CACHE_LIMIT {
        client.statement_cache.clear();
    }
    let start = std::time::Instant::now();
    let statement = client.prepare_typed_cached(sql, types).await?;
    let prepared = start.elapsed();
    let rows = client.query(&statement, params).await?;
    tracing::trace!(target: "imora::sql", ?prepared, total = ?start.elapsed(), rows = rows.len(), "{sql}");
    Ok(rows)
}

/// the database: a pool of connections, cheap to clone.
#[derive(Clone)]
pub struct Db {
    pool: Pool,
}

/// gallery's driver opens every session in utc with iso dates, so text dates without an offset and
/// date casts read the same on both servers. a url with its own `options` keeps them.
const SESSION_OPTIONS: &str = "-c TimeZone=UTC -c DateStyle=ISO";

/// opens the pool on `url` and checks one connection can be made.
pub async fn connect(url: &str) -> anyhow::Result<Db> {
    let mut config: tokio_postgres::Config = url.parse()?;
    if config.get_options().is_none() {
        config.options(SESSION_OPTIONS);
    }
    let manager = Manager::from_config(config, NoTls, ManagerConfig { recycling_method: RecyclingMethod::Fast });
    let pool = Pool::builder(manager).build()?;
    drop(pool.get().await?);
    Ok(Db { pool })
}

impl Db {
    /// starts a transaction on a connection of its own.
    pub async fn transaction(&mut self) -> Result<Tx, DbError> {
        let client = self.pool.get().await?;
        client.batch_execute("begin").await?;
        Ok(Tx { client: Some(client) })
    }
}

impl Executor for Db {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        types: &'a [Type],
        params: &'a [Param<'a>],
    ) -> BoxFuture<'a, Result<Vec<Row>, DbError>> {
        Box::pin(async move {
            let client = self.pool.get().await?;
            run(&client, sql, types, params).await
        })
    }
}

/// a transaction, rolled back when dropped without [`Tx::commit`].
pub struct Tx {
    client: Option<Object>,
}

impl Tx {
    pub async fn commit(mut self) -> Result<(), DbError> {
        let client = self.client.take().expect("a transaction commits once");
        client.batch_execute("commit").await?;
        Ok(())
    }
}

impl Drop for Tx {
    fn drop(&mut self) {
        // the connection goes back to the pool only once the rollback has run.
        if let Some(client) = self.client.take() {
            tokio::spawn(async move {
                if let Err(error) = client.batch_execute("rollback").await {
                    tracing::warn!("rolling back a dropped transaction: {error}");
                }
            });
        }
    }
}

impl Executor for Tx {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        types: &'a [Type],
        params: &'a [Param<'a>],
    ) -> BoxFuture<'a, Result<Vec<Row>, DbError>> {
        Box::pin(async move {
            let client = self.client.as_ref().expect("a committed transaction runs no more statements");
            run(client, sql, types, params).await
        })
    }
}

/// shorthands on any executor, with typed parameters whose types postgres infers.
pub trait ExecutorExt: Executor {
    /// the first row, if there is one.
    fn query_opt<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [Param<'a>],
    ) -> impl Future<Output = Result<Option<Row>, DbError>> + Send + 'a {
        async move { Ok(self.query(sql, &[], params).await?.into_iter().next()) }
    }

    /// every row.
    fn query_all<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [Param<'a>],
    ) -> impl Future<Output = Result<Vec<Row>, DbError>> + Send + 'a {
        self.query(sql, &[], params)
    }

    /// runs a statement for its effect.
    fn run<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [Param<'a>],
    ) -> impl Future<Output = Result<(), DbError>> + Send + 'a {
        async move { self.query(sql, &[], params).await.map(drop) }
    }
}

impl<E: Executor + ?Sized> ExecutorExt for E {}
