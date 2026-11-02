use std::io::Read;

use tokio_postgres::{Client, NoTls};

use super::migrations;

/// `DatabaseLock.Migrations`, held by gallery while it migrates.
const MIGRATIONS_LOCK: i64 = 200;

const PGVECTOR: &[u8] = include_bytes!("bootstrap/pgvector.sql.gz");
const VECTORCHORD: &[u8] = include_bytes!("bootstrap/vectorchord.sql.gz");

/// a vector extension gallery runs on: its name in postgres, its name for people, the versions
/// gallery accepts and the dump made with it.
struct Extension {
    name: &'static str,
    label: &'static str,
    range: ((u64, u64), (u64, u64)),
    sql: &'static [u8],
}

/// `VECTOR_EXTENSIONS`, in the order gallery prefers them.
const EXTENSIONS: [Extension; 2] = [
    Extension { name: "vchord", label: "VectorChord", range: ((0, 3), (2, 0)), sql: VECTORCHORD },
    Extension { name: "vector", label: "pgvector", range: ((0, 5), (1, 0)), sql: PGVECTOR },
];

/// `DB_VECTOR_EXTENSION` as the extension's name in postgres.
pub fn configured_vector_extension() -> anyhow::Result<Option<&'static str>> {
    match std::env::var("DB_VECTOR_EXTENSION").ok().filter(|v| !v.is_empty()).as_deref() {
        None => Ok(None),
        Some("pgvector") => Ok(Some("vector")),
        Some("vectorchord") => Ok(Some("vchord")),
        Some(other) => anyhow::bail!("DB_VECTOR_EXTENSION must be pgvector or vectorchord, not {other}"),
    }
}

/// brings the database at `url` to imora's schema, noodle gallery 5.10's with immich 3.4.0-rc.1's migrations:
/// an empty database gets gallery 5.7.0's schema first, then the migrations gallery and immich have since
/// run. it all runs under gallery's migration lock and in one transaction, so a gallery or another imora
/// starting on the same database waits for it, and a failure leaves the database as it was.
pub async fn bootstrap(url: &str) -> anyhow::Result<()> {
    let config: tokio_postgres::Config = url.parse()?;
    let (client, connection) = config.connect(NoTls).await?;
    let connection = tokio::spawn(async move {
        if let Err(error) = connection.await {
            tracing::warn!("database bootstrap connection: {error}");
        }
    });
    let result = if std::env::var("DB_SKIP_MIGRATIONS").as_deref() == Ok("true") {
        migrations::check(&client).await
    } else {
        locked(&client).await
    };
    drop(client);
    let _ = connection.await;
    result
}

/// `imora hand-back`: undoes imora's own migrations on the database at `url`, under gallery's migration lock and
/// in one transaction, for a gallery or imora build without them. see [`migrations::hand_back`].
pub async fn hand_back(url: &str) -> anyhow::Result<()> {
    let config: tokio_postgres::Config = url.parse()?;
    let (client, connection) = config.connect(NoTls).await?;
    let connection = tokio::spawn(async move {
        if let Err(error) = connection.await {
            tracing::warn!("database hand back connection: {error}");
        }
    });
    client.execute("select pg_advisory_lock($1)", &[&MIGRATIONS_LOCK]).await?;
    let result = async {
        client.batch_execute("begin").await?;
        let undone = migrations::hand_back(&client).await?;
        client.batch_execute("commit").await?;
        anyhow::Ok(undone)
    }
    .await;
    if result.is_err() {
        let _ = client.batch_execute("rollback").await;
    }
    let _ = client.execute("select pg_advisory_unlock($1)", &[&MIGRATIONS_LOCK]).await;
    drop(client);
    let _ = connection.await;
    match result?.as_slice() {
        [] => tracing::info!("Imora's own migrations were not run on this database, nothing to hand back"),
        undone => tracing::info!("Handed the database back: undid {}", undone.join(", ")),
    }
    Ok(())
}

async fn locked(client: &Client) -> anyhow::Result<()> {
    client.execute("select pg_advisory_lock($1)", &[&MIGRATIONS_LOCK]).await?;
    let result = prepare(client).await;
    if result.is_err() {
        let _ = client.batch_execute("rollback").await;
    }
    let _ = client.execute("select pg_advisory_unlock($1)", &[&MIGRATIONS_LOCK]).await;
    result
}

async fn prepare(client: &Client) -> anyhow::Result<()> {
    let row = client
        .query_one(
            "select current_database()::text, to_regclass('public.kysely_migrations') is not null,
               exists (select 1 from pg_tables where schemaname = 'public'), current_setting('server_version_num')::int",
            &[],
        )
        .await?;
    let (database, migrated, tables, version): (String, bool, bool, i32) =
        (row.get(0), row.get(1), row.get(2), row.get(3));
    if !migrated && tables {
        tracing::warn!("database {database} has tables but not gallery's schema, imora leaves it as it is");
        return Ok(());
    }
    if version < 140_000 {
        anyhow::bail!(
            "Invalid PostgreSQL version. Found {version}, but needed >=14.0.0. Please use a supported version."
        );
    }

    let extension = if migrated { chosen_extension(client).await? } else { vector_extension(client).await? };
    client.batch_execute("begin").await?;
    if !migrated {
        let mut sql = String::new();
        flate2::read::GzDecoder::new(extension.sql).read_to_string(&mut sql)?;
        tracing::info!("database {database} is empty, creating gallery 5.7.0's schema with {}", extension.label);
        client.batch_execute(&sql).await?;
        // the dump empties the search path for the session. `DisablePostgresJit` is one of its rows, but a role
        // setting is no part of a schema dump.
        client.batch_execute("reset all; alter role current_user set jit = off").await?;
    }
    rename_upstream_function(client).await?;
    let context = migrations::Context { vector_extension: extension.name };
    let count = migrations::migrate(client, &context).await?;
    client.batch_execute("commit").await?;
    if count > 0 {
        tracing::info!("ran {count} migrations on database {database}");
    } else {
        tracing::debug!("database {database} is up to date");
    }
    Ok(())
}

/// the names of the migrations gallery 5.7.0 had run, the rows of the dumps.
pub(super) fn dump_migrations() -> anyhow::Result<Vec<String>> {
    let mut names = Vec::new();
    for extension in &EXTENSIONS {
        let mut sql = String::new();
        flate2::read::GzDecoder::new(extension.sql).read_to_string(&mut sql)?;
        names.extend(migration_names(&sql).map(str::to_owned));
    }
    names.sort();
    names.dedup();
    Ok(names)
}

fn migration_names(sql: &str) -> impl Iterator<Item = &str> {
    sql.lines()
        .filter_map(|line| line.strip_prefix("INSERT INTO public.kysely_migrations VALUES ('"))
        .filter_map(|rest| rest.split_once('\'').map(|(name, _)| name))
}

/// an immich or gallery database calls its uuid function `immich_uuid_v7`: renamed `imora_uuid_v7`, with the
/// functions and the schema tool's overrides that call it. the migrations call it by imora's name. imora
/// before its migrations renamed only the function's own override row.
async fn rename_upstream_function(client: &Client) -> anyhow::Result<()> {
    let row = client
        .query_one(
            "select exists (select 1 from pg_proc where proname = 'immich_uuid_v7'),
               exists (select 1 from pg_proc where proname = 'imora_uuid_v7')",
            &[],
        )
        .await?;
    let (upstream, ours): (bool, bool) = (row.get(0), row.get(1));
    if upstream && !ours {
        client
            .batch_execute(
                "alter function immich_uuid_v7 rename to imora_uuid_v7;
                do $$
                declare f oid;
                begin
                  for f in select p.oid from pg_proc p join pg_namespace n on n.oid = p.pronamespace
                    where n.nspname = 'public' and p.prosrc like '%immich_uuid_v7%' loop
                    execute replace(pg_get_functiondef(f), 'immich_uuid_v7', 'imora_uuid_v7');
                  end loop;
                end $$;",
            )
            .await?;
        tracing::info!("renamed the database function immich_uuid_v7 to imora_uuid_v7");
    }
    if (upstream || ours) && migrations::table_exists(client, "migration_overrides").await? {
        client
            .batch_execute(
                "update migration_overrides set name = replace(name, 'immich_uuid_v7', 'imora_uuid_v7'),
                  value = replace(value::text, 'immich_uuid_v7', 'imora_uuid_v7')::jsonb
                  where name like '%immich_uuid_v7%' or value::text like '%immich_uuid_v7%'",
            )
            .await?;
    }
    Ok(())
}

/// `getVectorExtension`: `DB_VECTOR_EXTENSION`, else the first of gallery's extensions postgres has.
async fn chosen_extension(client: &Client) -> anyhow::Result<&'static Extension> {
    if let Some(name) = configured_vector_extension()? {
        return Ok(EXTENSIONS.iter().find(|e| e.name == name).expect("a known extension"));
    }
    let rows =
        client.query("select name::text from pg_available_extensions where name in ('vchord', 'vector')", &[]).await?;
    let available: Vec<String> = rows.iter().map(|row| row.get(0)).collect();
    EXTENSIONS
        .iter()
        .find(|e| available.iter().any(|name| name == e.name))
        .ok_or_else(|| anyhow::anyhow!("No vector extension found. Available extensions: vchord, vector"))
}

/// `getVectorExtension` and the version checks of `DatabaseService.onBootstrap`.
async fn vector_extension(client: &Client) -> anyhow::Result<&'static Extension> {
    let rows = client
        .query(
            "select name::text, default_version::text from pg_available_extensions where name in ('vchord', 'vector')",
            &[],
        )
        .await?;
    let available =
        |name: &str| rows.iter().find(|row| row.get::<_, String>(0) == name).map(|row| row.get::<_, String>(1));
    let extension = match configured_vector_extension()? {
        Some(name) => EXTENSIONS.iter().find(|e| e.name == name).expect("a known extension"),
        None => EXTENSIONS
            .iter()
            .find(|e| available(e.name).is_some())
            .ok_or_else(|| anyhow::anyhow!("No vector extension found. Available extensions: vchord, vector"))?,
    };
    let Some(version) = available(extension.name) else {
        anyhow::bail!(
            "The {} extension is not available in this Postgres instance.\n    If using a container image, ensure the image has the extension installed.",
            extension.label
        );
    };
    if !in_range(&version, extension.range) {
        let ((min_major, min_minor), (max_major, max_minor)) = extension.range;
        anyhow::bail!(
            "The {} extension version is {version}, but Imora only supports >={min_major}.{min_minor} <{max_major}.{max_minor}.",
            extension.label
        );
    }
    Ok(extension)
}

/// whether `version` is at least `min` and below `max`, `0.0.0` being a nightly that never is.
fn in_range(version: &str, (min, max): ((u64, u64), (u64, u64))) -> bool {
    let mut parts = version.split(['.', '-', '+']).map(|part| part.parse::<u64>().ok());
    let (Some(Some(major)), minor, patch) = (parts.next(), parts.next().flatten(), parts.next().flatten()) else {
        return false;
    };
    let (minor, patch) = (minor.unwrap_or(0), patch.unwrap_or(0));
    (major, minor, patch) != (0, 0, 0) && (major, minor) >= min && (major, minor) < max
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        let vchord = EXTENSIONS[0].range;
        let vector = EXTENSIONS[1].range;
        assert!(in_range("0.4.3", vchord));
        assert!(in_range("1.0.0", vchord));
        assert!(!in_range("0.2.1", vchord));
        assert!(!in_range("2.0.0", vchord));
        assert!(in_range("0.8.0", vector));
        assert!(in_range("0.5", vector));
        assert!(!in_range("0.4.4", vector));
        assert!(!in_range("0.0.0", vector));
        assert!(!in_range("nightly", vector));
    }

    #[test]
    fn dumps() {
        for extension in &EXTENSIONS {
            let mut sql = String::new();
            flate2::read::GzDecoder::new(extension.sql).read_to_string(&mut sql).unwrap();
            assert!(sql.contains(&format!("CREATE EXTENSION IF NOT EXISTS {} WITH SCHEMA public;", extension.name)));
            assert!(sql.contains("INSERT INTO public.kysely_migrations VALUES"));
            // psql's meta commands would not run through tokio-postgres.
            assert!(!sql.lines().any(|line| line.starts_with('\\')));
        }
    }

    #[test]
    fn known() {
        let known = dump_migrations().unwrap();
        assert_eq!(known.len(), 165);
        assert!(known.iter().any(|name| name == "1744910873969-InitialMigration"));
        assert!(known.iter().any(|name| name == "1793300000000-ClearPreOptionMFaceRepairScans"));
    }
}
