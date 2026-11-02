use std::collections::HashSet;

use anyhow::Context as _;
use futures_util::future::BoxFuture;
use tokio_postgres::Client;

mod code;

/// the advisory lock kysely's postgres adapter takes around each run of a migrator.
const KYSELY_LOCK: i64 = 3_853_314_791_062_309_107;

/// `renamedMigrations`: rows older gallery builds recorded in `kysely_migrations` under a name that has no
/// migration any more, with the name of the same migration now, or none for a row that is only dropped.
const RENAMED: [(&str, Option<&str>); 6] = [
    ("1776735180298-ChangeDurationToInteger", Some("1777667825574-ChangeDurationToInteger")),
    ("1772810000000-AddThumbnailCropYToSharedSpace", Some("1772815000000-AddThumbnailCropYToSharedSpace")),
    ("1782000000000-AddFaceRepairScanFlaggedFace", Some("1781500000000-AddFaceRepairScanFlaggedFace")),
    ("1783000000000-AddFaceRepairScanInFlightIndex", Some("1783050000000-AddFaceRepairScanInFlightIndex")),
    ("1793000000000-ClearPreOptionMFaceRepairScans", Some("1793300000000-ClearPreOptionMFaceRepairScans")),
    ("1773846750001-AddPersonNameTrigramIndex", None),
];

/// the ledger a migration is recorded in: upstream's in `kysely_migrations`, the fork's in `gallery_migrations`,
/// and imora's own, which neither gallery nor immich read, in `imora_migrations`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ledger {
    Upstream,
    Gallery,
    Imora,
}

impl Ledger {
    fn table(self) -> &'static str {
        match self {
            Ledger::Upstream => "kysely_migrations",
            Ledger::Gallery => "gallery_migrations",
            Ledger::Imora => "imora_migrations",
        }
    }

    fn lock_table(self) -> &'static str {
        match self {
            Ledger::Upstream => "kysely_migrations_lock",
            Ledger::Gallery => "gallery_migrations_lock",
            Ledger::Imora => "imora_migrations_lock",
        }
    }
}

/// what a migration's code needs to know about the database.
pub struct Context {
    /// the vector extension gallery would pick, `vchord` or `vector`.
    pub vector_extension: &'static str,
}

type Code = for<'a> fn(&'a Client, &'a Context) -> BoxFuture<'a, anyhow::Result<()>>;

enum Body {
    Sql(&'static str),
    Code(Code),
}

struct Migration {
    name: &'static str,
    ledger: Ledger,
    body: Body,
}

macro_rules! upstream {
    ($name:literal) => {
        Migration {
            name: $name,
            ledger: Ledger::Upstream,
            body: Body::Sql(include_str!(concat!("migrations/upstream/", $name, ".sql"))),
        }
    };
}

macro_rules! gallery {
    ($name:literal) => {
        Migration {
            name: $name,
            ledger: Ledger::Gallery,
            body: Body::Sql(include_str!(concat!("migrations/gallery/", $name, ".sql"))),
        }
    };
    ($name:literal, $code:path) => {
        Migration { name: $name, ledger: Ledger::Gallery, body: Body::Code($code) }
    };
}

macro_rules! imora {
    ($name:literal) => {
        Migration {
            name: $name,
            ledger: Ledger::Imora,
            body: Body::Sql(include_str!(concat!("migrations/imora/", $name, ".sql"))),
        }
    };
}

/// immich's migrations after 3.2 up to 3.4.0-rc.1, and every fork migration of noodle gallery 5.10. the
/// upstream ones up to immich 3.2 come with the bootstrap dump, see [`upstream_base`].
const MIGRATIONS: &[Migration] = &[
    upstream!("1789419229196-ConvertUserOAuthIdEmptyStringToNull"),
    upstream!("1790587508209-RenameGeoNamesCountries"),
    upstream!("1790616293884-PersonSharing"),
    upstream!("1790693088454-AddPersonUserTableSharedBySharedWithConstraint"),
    upstream!("1792213725597-AddAssetFaceAssetState"),
    upstream!("1792511451454-AddPasskeyTable"),
    upstream!("1792517020180-AddUpdateIdIndexes"),
    upstream!("1792568637987-AddAssetOwnerIdUpdateIdIndex"),
    gallery!("1772230000000-CreateStorageMigrationLogTable"),
    gallery!("1772240000000-CreateSharedSpaceTables"),
    gallery!("1772250000000-AddShowInTimelineToSharedSpaceMember"),
    gallery!("1772260000000-AddThumbnailAssetIdToSharedSpace"),
    gallery!("1772270000000-AddColorToSharedSpace"),
    gallery!("1772782339000-AddPetDetectionColumns"),
    gallery!("1772790000000-AddLastActivityAtToSharedSpace"),
    gallery!("1772800000000-AddLastViewedAtToSharedSpaceMember"),
    gallery!("1772810000000-AddSharedSpaceActivityTable"),
    gallery!("1772815000000-AddThumbnailCropYToSharedSpace"),
    gallery!("1772820000000-AddSharedSpaceFaceRecognition"),
    gallery!("1774215658876-AddSharedSpaceLibraryTable"),
    gallery!("1774300000000-CreateUserGroupTables"),
    gallery!("1775000000000-AddPetsEnabledToSharedSpace"),
    gallery!("1775100000000-AddAssetDuplicateChecksum"),
    gallery!("1775100000000-DropSpacePersonThumbnailPath"),
    gallery!("1775300000000-AddSharedSpaceAlbumTable"),
    gallery!("1776000000000-AddClassificationTables"),
    gallery!("1777000000000-AddSpacePersonCounts"),
    gallery!("1777000000000-AdminScopedClassification", code::admin_scoped_classification),
    gallery!("1778000000000-MoveClassificationToConfig", code::move_classification_to_config),
    gallery!("1778100000000-SharedSpaceAuditTables"),
    gallery!("1778110000000-AddSharedSpaceMemberSyncColumns"),
    gallery!("1778120000000-AddSharedSpaceAssetSyncColumns"),
    gallery!("1778200000000-LibraryAuditTables"),
    gallery!("1778210000000-AddLibrarySyncColumns"),
    gallery!("1778300000000-AddLibraryUserTable"),
    gallery!("1778400000000-AddFaceIdentities", code::add_face_identities),
    gallery!("1778500000000-AddSpacePersonRepresentativeFaceSource"),
    gallery!("1778600000000-SortSpacePeopleByNameIndex"),
    gallery!("1778700000000-AddSharedSpaceFaceMatchBackfillTarget"),
    gallery!("1778800000000-ReconcileFaceIdentityIndexOverrides", code::reconcile_face_identity_index_overrides),
    gallery!("1778800000000-TrimSpacePersonNameIndex"),
    gallery!("1779000000000-AddSharedSpaceAlbumUserTables"),
    gallery!("1779100000000-AddSharedSpaceAlbumCreateSideTriggers"),
    gallery!("1779200000000-AddSharedSpaceAlbumDeleteSideTriggers"),
    gallery!("1779300000000-FixUserHasAlbumPathSoftDeleted"),
    gallery!("1779309791424-SharedSpaceAlbumAssetAuditTable"),
    gallery!("1780000000000-AddFaceRepairScan"),
    gallery!("1781000000000-AddFaceRepairDecline", code::add_face_repair_decline),
    gallery!("1781181889688-SharedSpaceLibraryAssetAuditTable"),
    gallery!("1781500000000-AddFaceRepairScanFlaggedFace"),
    gallery!("1782000000000-AddAssetExifDescriptionTrigramIndex"),
    gallery!("1782050000000-AddAlbumSoftDeleteSharedSpaceAlbumTrigger"),
    gallery!("1782100000000-FixSharedSpaceAlbumGrantRelinkCreateId"),
    gallery!("1782300000000-AddSharedSpaceAlbumAuditSyncIndexes"),
    gallery!("1783000000000-AddAlbumSpaceAssetTable"),
    gallery!("1783050000000-AddFaceRepairScanInFlightIndex"),
    gallery!("1783100000000-AddAlbumSpaceAssetSyncAndAudit"),
    gallery!("1783628194057-DisablePostgresJit"),
    gallery!("1783700000000-FixSharedSpaceMemberJoinGrantCreateId"),
    gallery!("1784000000000-FixFaceRepairScanInFlightIndexOverride"),
    gallery!("1784800000000-RepairSharedSpaceAlbumGrantDrift"),
    gallery!("1785000000000-CreatePetSearchTable", code::create_pet_search_table),
    gallery!("1785200000000-AddSpeciesToPetSearch"),
    gallery!("1787000000000-AddFacePersonVerdict", code::add_face_person_verdict),
    gallery!("1787100000000-DropPersonFksBeforeClusterGroups", code::drop_person_fks_before_cluster_groups),
    gallery!("1788000000000-ReconcileFacePersonVerdictConstraints"),
    gallery!("1789000000000-AddFacePersonVerdictStatusCreatedAtIdIndex"),
    gallery!("1790000000000-FixFaceRepairScanInFlightIndex"),
    gallery!("1790900000000-SplitSharedPersonGroups"),
    gallery!("1791000000000-RepointFaceReviewToPersonGroup", code::repoint_face_review_to_person_group),
    gallery!("1792123120451-AddSharedLinkSpaceId"),
    gallery!("1793000000000-AddSharedSpaceAlbumHidden"),
    gallery!("1793100000000-AddSharedSpaceAlbumFolderTable"),
    gallery!("1793200000000-SharedSpaceAlbumFolderAuditTable"),
    gallery!("1793300000000-ClearPreOptionMFaceRepairScans"),
    gallery!("1794000000000-AddAssetFavoriteTables"),
    gallery!("1794100000000-DropAssetIsFavoriteColumn"),
    gallery!("1796000000000-AddAssetFaceCreatedBy"),
    gallery!("1797000000000-AddAssetLocalDateTimeIndex"),
    gallery!("1798000000000-AddSharedLinkSpaceTable"),
    gallery!("1798100000000-AddAssetFaceCreatorTable"),
    gallery!("1798200000000-DropLibraryCreateId"),
    gallery!("1798500000000-AddAssetJobStatusGalleryTable"),
    gallery!("1798600000000-AddPersonIdentityTable"),
    gallery!("1798700000000-AddPersonPetTable"),
    gallery!("1798800000000-RestoreAssetIsFavoriteProjection"),
    gallery!("1798900000000-MoveVideoTrimToSidecar"),
    gallery!("1799000000000-AddAssetImageAdjustTable"),
    gallery!("1799100000000-AddSharedSpaceEditorMemberPermissions"),
    gallery!("1799500000000-AddCleanupTables"),
    gallery!("1799600000000-AddAssetQualityScreenshotVersion"),
    gallery!("1799700000000-AddAssetSpatialSceneTable"),
];

/// imora's own migrations, run after gallery's and upstream's. they build gallery's design for adopting upstream's
/// person groups, `specs/2026-10-28-adopt-upstream-person-groups-design.md` on gallery's
/// `spec/adopt-upstream-person-groups` branch, ahead of gallery. each is named after the slice of that design
/// whose schema change it makes, so the gallery migration of the same slice can take its place once gallery
/// ships it. slice 5 changes no schema in imora: face review reads filter by the face owner instead.
const IMORA: &[Migration] = &[
    imora!("1800004000000-AdoptPersonGroupsSlice4PersonIdentityByGroup"),
    imora!("1800006000000-AdoptPersonGroupsSlice6DropPersonGroupIndex"),
];

/// how each imora migration is undone, newest first: slice 6 splits the groups again with gallery's own split,
/// the one `1790900000000-SplitSharedPersonGroups` runs, then puts the index back, and slice 4 gives each
/// identity link its owner back, parking the links that would break the one person per owner and identity rule.
const IMORA_DOWN: &[(&str, &[&str])] = &[
    (
        "1800006000000-AdoptPersonGroupsSlice6DropPersonGroupIndex",
        &[
            include_str!("migrations/gallery/1790900000000-SplitSharedPersonGroups.sql"),
            include_str!("migrations/imora/1800006000000-AdoptPersonGroupsSlice6DropPersonGroupIndex.down.sql"),
        ],
    ),
    (
        "1800004000000-AdoptPersonGroupsSlice4PersonIdentityByGroup",
        &[include_str!("migrations/imora/1800004000000-AdoptPersonGroupsSlice4PersonIdentityByGroup.down.sql")],
    ),
];

/// the gallery migrations that, once gallery ships them, make the same change as an imora one. empty until
/// gallery releases its own slices: a database migrated by such a gallery records them in `gallery_migrations`,
/// and imora then counts its own migration as done instead of running it again.
const GALLERY_EQUIVALENTS: &[(&str, &str)] = &[];

/// the migration's sql as imora runs it: upstream's uuid function is `imora_uuid_v7` here.
async fn exec(client: &Client, sql: &str) -> anyhow::Result<()> {
    client.batch_execute(&sql.replace("immich_uuid_v7", "imora_uuid_v7")).await?;
    Ok(())
}

fn names(ledger: Ledger) -> Vec<&'static str> {
    MIGRATIONS.iter().chain(IMORA).filter(|m| m.ledger == ledger).map(|m| m.name).collect()
}

/// immich's migrations up to 3.2, which gallery 5.7.0 shipped: the upstream rows of the bootstrap dump.
fn upstream_base() -> anyhow::Result<Vec<String>> {
    let gallery = names(Ledger::Gallery);
    Ok(super::bootstrap::dump_migrations()?
        .into_iter()
        .filter(|name| !gallery.contains(&name.as_str()) && !RENAMED.iter().any(|(from, _)| from == name))
        .collect())
}

/// every upstream migration imora knows, up to immich 3.4.0-rc.1.
fn upstream_names() -> anyhow::Result<Vec<String>> {
    let mut all = upstream_base()?;
    all.extend(names(Ledger::Upstream).into_iter().map(str::to_owned));
    Ok(all)
}

pub(super) async fn table_exists(client: &Client, table: &str) -> anyhow::Result<bool> {
    Ok(client.query_one("select to_regclass($1) is not null", &[&table]).await?.get(0))
}

async fn recorded(client: &Client, ledger: Ledger) -> anyhow::Result<HashSet<String>> {
    if !table_exists(client, ledger.table()).await? {
        return Ok(HashSet::new());
    }
    let rows = client.query(&format!(r#"select "name"::text from "{}""#, ledger.table()), &[]).await?;
    Ok(rows.iter().map(|row| row.get(0)).collect())
}

/// `bootstrapGalleryLedger`, which gallery 5.9 added: brings the ledgers of any earlier build to the split
/// layout, fork rows in `gallery_migrations` and upstream rows in `kysely_migrations`, renaming or dropping the
/// rows whose migration has another name now. it refuses a database with a migration imora does not know.
async fn split_ledgers(client: &Client, upstream: &[String]) -> anyhow::Result<()> {
    if !table_exists(client, "kysely_migrations").await? {
        return Ok(());
    }
    client
        .batch_execute(
            r#"create table if not exists "gallery_migrations" ("name" varchar(255) not null primary key, "timestamp" varchar(255) not null)"#,
        )
        .await?;

    let gallery = names(Ledger::Gallery);
    let snapshot = recorded(client, Ledger::Upstream).await?;
    let mut present = snapshot.clone();
    let (mut renamed, mut deleted) = (0, 0);
    for (from, to) in RENAMED {
        if !present.contains(from) {
            continue;
        }
        match to {
            Some(to) if !present.contains(to) => {
                // a stock migrator wants the rows sorted by timestamp in name order, so the renamed row takes at
                // least the newest timestamp of the upstream rows named before it.
                client
                    .execute(
                        r#"update "kysely_migrations" set "name" = $1, "timestamp" = GREATEST("timestamp",
                          (SELECT max("timestamp") FROM "kysely_migrations" WHERE "name" < $1 AND NOT "name" = ANY($2)))
                          where "name" = $3"#,
                        &[&to, &gallery, &from],
                    )
                    .await?;
                present.insert(to.to_owned());
                renamed += 1;
            }
            _ => {
                client.execute(r#"delete from "kysely_migrations" where "name" = $1"#, &[&from]).await?;
                deleted += 1;
            }
        }
    }

    client
        .execute(
            r#"insert into "gallery_migrations" ("name", "timestamp")
              select "name", "timestamp" from "kysely_migrations" where "name" = ANY($1)
              on conflict ("name") do nothing"#,
            &[&gallery],
        )
        .await?;
    let moved = client.execute(r#"delete from "kysely_migrations" where "name" = ANY($1)"#, &[&gallery]).await?;
    let message =
        format!("Migration ledgers: {renamed} renamed, {deleted} deleted, {moved} moved to gallery_migrations");
    if renamed + deleted + moved > 0 {
        tracing::info!("{message}");
    } else {
        tracing::debug!("{message}");
    }

    if let Some(newer) =
        recorded(client, Ledger::Gallery).await?.into_iter().filter(|n| !gallery.contains(&n.as_str())).max()
    {
        anyhow::bail!(
            "Gallery migration \"{newer}\" was recorded by a newer Gallery release than Imora supports. Undo it with that release first. Nothing was changed."
        );
    }
    if let Some(unknown) = snapshot
        .into_iter()
        .filter(|n| {
            !upstream.contains(n) && !gallery.contains(&n.as_str()) && !RENAMED.iter().any(|(from, _)| from == n)
        })
        .min()
    {
        anyhow::bail!(
            "This database was migrated by a newer Immich release than Imora supports: migration \"{unknown}\" is not part of it. Imora supports Immich databases up to migration \"{}\" (Immich 3.4.0-rc.1). Restore the database backup taken before the newer Immich started. Nothing was changed.",
            upstream.last().map_or("", String::as_str)
        );
    }
    Ok(())
}

/// what kysely's migrator makes sure of before each run: its ledger, its lock table and the lock row.
async fn ensure_ledger(client: &Client, ledger: Ledger) -> anyhow::Result<()> {
    let (table, lock) = (ledger.table(), ledger.lock_table());
    client
        .batch_execute(&format!(
            r#"create table if not exists "{table}" ("name" varchar(255) not null primary key, "timestamp" varchar(255) not null);
            create table if not exists "{lock}" ("id" varchar(255) not null primary key, "is_locked" integer default 0 not null);
            insert into "{lock}" ("id", "is_locked") select 'migration_lock', 0
              where not exists (select 1 from "{lock}" where "id" = 'migration_lock');"#
        ))
        .await?;
    Ok(())
}

/// kysely's `acquireMigrationLock`, taken inside the transaction the migrations run in.
async fn lock(client: &Client) -> anyhow::Result<()> {
    client
        .batch_execute(&format!(
            "with set_timeout as (select set_config('lock_timeout', '3600000', true) as config_val)
            select pg_advisory_lock({KYSELY_LOCK}) from set_timeout"
        ))
        .await?;
    Ok(())
}

async fn unlock(client: &Client) -> anyhow::Result<()> {
    client.batch_execute(&format!("select pg_advisory_unlock({KYSELY_LOCK})")).await?;
    Ok(())
}

/// `migrateGalleryToLatest`, inside the transaction the caller opened: splits the ledgers, then runs the
/// pending migrations of both in one name order, each recorded in its own ledger. the single order matters,
/// an older gallery database drops its fork foreign keys before upstream's `ClusterGroups`. returns how many
/// migrations ran.
pub async fn migrate(client: &Client, context: &Context) -> anyhow::Result<usize> {
    let upstream = upstream_names()?;
    split_ledgers(client, &upstream).await?;

    let done_upstream = recorded(client, Ledger::Upstream).await?;
    let done_gallery = recorded(client, Ledger::Gallery).await?;
    if let Some(missing) = upstream_base()?.into_iter().find(|name| !done_upstream.contains(name)) {
        anyhow::bail!(
            "This database lacks the migration \"{missing}\" of Immich 3.2. Imora takes over databases from Immich 3.2 or Noodle Gallery 5.7.0 on, start one of them on it first."
        );
    }
    let mut pending: Vec<&Migration> = MIGRATIONS
        .iter()
        .filter(|m| match m.ledger {
            Ledger::Upstream => !done_upstream.contains(m.name),
            Ledger::Gallery => !done_gallery.contains(m.name),
            Ledger::Imora => false,
        })
        .collect();
    pending.sort_by_key(|m| m.name);

    for migration in &pending {
        ensure_ledger(client, migration.ledger).await?;
        lock(client).await?;
        match migration.body {
            Body::Sql(sql) => exec(client, sql).await,
            Body::Code(code) => code(client, context).await,
        }
        .with_context(|| format!("Migration \"{}\" failed", migration.name))?;
        client
            .execute(
                &format!(
                    r#"insert into "{}" ("name", "timestamp")
                    values ($1, to_char(clock_timestamp() at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"'))"#,
                    migration.ledger.table()
                ),
                &[&migration.name],
            )
            .await?;
        unlock(client).await?;
        tracing::info!("Migration \"{}\" succeeded", migration.name);
    }
    // gallery's closing `migrateToLatest` of both migrators, which leaves both ledgers and their lock rows.
    for ledger in [Ledger::Upstream, Ledger::Gallery] {
        ensure_ledger(client, ledger).await?;
        lock(client).await?;
        unlock(client).await?;
    }
    Ok(pending.len() + migrate_imora(client).await?)
}

/// imora's own migrations, once gallery's and upstream's are all in, under the same lock and transaction.
async fn migrate_imora(client: &Client) -> anyhow::Result<usize> {
    ensure_ledger(client, Ledger::Imora).await?;
    let done = recorded(client, Ledger::Imora).await?;
    check_imora(client, &done).await?;
    let done_gallery = recorded(client, Ledger::Gallery).await?;
    let mut count = 0;
    for migration in IMORA.iter().filter(|m| !done.contains(m.name)) {
        lock(client).await?;
        let equivalent = GALLERY_EQUIVALENTS
            .iter()
            .find(|(imora, gallery)| *imora == migration.name && done_gallery.contains(*gallery));
        match (equivalent, &migration.body) {
            (Some((_, gallery)), _) => {
                tracing::info!("Migration \"{}\" was run by gallery as \"{gallery}\"", migration.name)
            }
            (None, Body::Sql(sql)) => {
                exec(client, sql).await.with_context(|| format!("Migration \"{}\" failed", migration.name))?
            }
            (None, Body::Code(_)) => unreachable!("imora's migrations are sql"),
        }
        client
            .execute(
                r#"insert into "imora_migrations" ("name", "timestamp")
                values ($1, to_char(clock_timestamp() at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"'))"#,
                &[&migration.name],
            )
            .await?;
        unlock(client).await?;
        tracing::info!("Migration \"{}\" succeeded", migration.name);
        count += 1;
    }
    Ok(count)
}

/// refuses a database where imora's ledger and the schema disagree: one migrated by a newer imora, or one whose
/// gallery side put back what imora's migrations took away. gallery ignores `imora_migrations`, so a gallery
/// that recreated the person group index or the owner of the identity links did so behind imora's back, and
/// running on would lose the people that share a group.
async fn check_imora(client: &Client, done: &HashSet<String>) -> anyhow::Result<()> {
    let known = names(Ledger::Imora);
    if let Some(unknown) = done.iter().filter(|n| !known.contains(&n.as_str())).min() {
        anyhow::bail!(
            "This database was migrated by a newer Imora release: migration \"{unknown}\" is not part of this one. Nothing was changed."
        );
    }
    let row = client
        .query_one(
            r#"select to_regclass('public."person_personGroupId_key"') is not null,
              exists (select from information_schema.columns
                where table_schema = 'public' and table_name = 'person_identity' and column_name = 'ownerId')"#,
            &[],
        )
        .await?;
    let (index, owner): (bool, bool) = (row.get(0), row.get(1));
    if done.contains(IMORA[1].name) && index {
        anyhow::bail!(
            "The person group index person_personGroupId_key is back although Imora's migration \"{}\" dropped it, a Gallery release changed the database since. Restore the backup taken before, or run `imora hand-back` before Gallery next time. Nothing was changed.",
            IMORA[1].name
        );
    }
    if done.contains(IMORA[0].name) && owner {
        anyhow::bail!(
            "person_identity has an ownerId column again although Imora's migration \"{}\" dropped it, a Gallery release changed the database since. Restore the backup taken before, or run `imora hand-back` before Gallery next time. Nothing was changed.",
            IMORA[0].name
        );
    }
    Ok(())
}

/// `imora hand-back`: undoes imora's own migrations, newest first, inside the transaction the caller opened, so
/// that a gallery or imora build without them runs on the database again. people that share a group are split
/// apart as gallery splits them, their shares and parked rows kept for the next upgrade to restore. returns the
/// migrations undone.
pub async fn hand_back(client: &Client) -> anyhow::Result<Vec<&'static str>> {
    let done = recorded(client, Ledger::Imora).await?;
    check_imora(client, &done).await?;
    let mut undone = Vec::new();
    for (name, statements) in IMORA_DOWN.iter().filter(|(name, _)| done.contains(*name)) {
        lock(client).await?;
        for sql in *statements {
            exec(client, sql).await.with_context(|| format!("Undoing migration \"{name}\" failed"))?;
        }
        client.execute(r#"delete from "imora_migrations" where "name" = $1"#, &[name]).await?;
        unlock(client).await?;
        tracing::info!("Migration \"{name}\" undone");
        undone.push(*name);
    }
    Ok(undone)
}

/// with `DB_SKIP_MIGRATIONS`: refuses a database with a migration imora does not know, warns about pending ones.
pub async fn check(client: &Client) -> anyhow::Result<()> {
    let upstream = upstream_names()?;
    let gallery = names(Ledger::Gallery);
    let mut unknown = Vec::new();
    let mut pending = 0;
    let done_upstream = recorded(client, Ledger::Upstream).await?;
    let done_gallery = recorded(client, Ledger::Gallery).await?;
    for name in done_upstream.iter().chain(&done_gallery) {
        let known =
            upstream.contains(name) || gallery.contains(&name.as_str()) || RENAMED.iter().any(|(from, _)| from == name);
        if !known {
            unknown.push(name.clone());
        }
    }
    for name in &upstream {
        pending += usize::from(!done_upstream.contains(name));
    }
    for name in gallery {
        pending += usize::from(!done_gallery.contains(name) && !done_upstream.contains(name));
    }
    let done_imora = recorded(client, Ledger::Imora).await?;
    check_imora(client, &done_imora).await?;
    pending += IMORA.iter().filter(|m| !done_imora.contains(m.name)).count();
    unknown.sort();
    if !unknown.is_empty() {
        anyhow::bail!(
            "This database was migrated by a release newer than Imora supports, it has the unknown migrations {}.",
            unknown.join(", ")
        );
    }
    if pending > 0 {
        tracing::warn!("DB_SKIP_MIGRATIONS is set and {pending} migrations are pending, imora's queries may fail");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known() {
        let base = upstream_base().unwrap();
        assert_eq!(base.len(), 96);
        assert_eq!(base.iter().max().unwrap(), "1787148183730-DeleteMismatchedMemoryAssets");
        assert_eq!(upstream_names().unwrap().len(), 104);
        assert_eq!(names(Ledger::Gallery).len(), 84);
        assert_eq!(names(Ledger::Imora).len(), 2);
        assert!(IMORA.iter().all(|m| m.name > MIGRATIONS.iter().map(|m| m.name).max().unwrap()));
        let down: Vec<&str> = IMORA_DOWN.iter().map(|(name, _)| *name).collect();
        let mut newest_first: Vec<&str> = IMORA.iter().map(|m| m.name).collect();
        newest_first.reverse();
        assert_eq!(down, newest_first);
        let mut all: Vec<&str> = MIGRATIONS.iter().chain(IMORA).map(|m| m.name).collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), MIGRATIONS.len() + IMORA.len());
        for (from, to) in RENAMED {
            assert!(!all.contains(&from));
            assert!(to.is_none_or(|to| upstream_names().unwrap().iter().any(|n| n == to) || all.contains(&to)));
        }
    }
}
