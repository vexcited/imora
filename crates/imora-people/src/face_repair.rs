//! gallery's admin face cleanup, `face-repair.service.ts`: faces whose nearest neighbours mostly
//! belong to another person of the same owner are flagged, reviewed, then moved or settled.

use std::collections::{HashMap, HashSet};

use futures_util::StreamExt;
use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use imora_core::{
    db::raw::iso_sql,
    error::{ApiError, ApiResult},
    jobs::{JobItem, db, worker::JobStatus},
    state::AppState,
};
use imora_js as js;

const DEFAULT_VOTE_WINDOW: i64 = 200;
const DEFAULT_VOTE_MARGIN: i64 = 2;
const DEFAULT_MAX_ATTRIBUTION_DISTANCE: f64 = 0.35;
const DEFAULT_MAX_FLAGGED_FRACTION: f64 = 0.5;
const DEFAULT_LARGE_CLUSTER_THRESHOLD: i64 = 50;
const OWNER_PEOPLE_PAGE_SIZE: i64 = 20;
const SCAN_PROGRESS_INTERVAL: i64 = 200;
const SCAN_PAGE_SIZE: usize = 500;
const SCAN_SEARCH_CONCURRENCY: usize = 8;
const STALE_SCAN_TIMEOUT_MS: i64 = 30 * 60 * 1000;
const PERSON_NOT_FOUND: &str = "face-repair:person-not-found";
const DESTINATION_MISSING: &str = "face-repair:destination-missing";
const FACES_NOT_IN_SNAPSHOT: &str = "face-repair:faces-not-in-snapshot";
const FACES_NOT_ELIGIBLE: &str = "face-repair:faces-not-eligible";

fn internal(error: anyhow::Error) -> ApiError {
    ApiError::internal(error)
}

/// a javascript number in json, whole values without a fraction.
fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9e15 { json!(value as i64) } else { json!(value) }
}

/// query parameters numbered from `$1`.
#[derive(Default)]
struct Params(Vec<String>);

impl Params {
    fn push(&mut self, value: impl ToString) -> String {
        self.0.push(value.to_string());
        format!("${}", self.0.len())
    }

    fn uuids(&mut self, ids: &[String]) -> String {
        format!("{}::uuid[]", self.push(format!("{{{}}}", ids.join(","))))
    }
}

// verdicts, `FaceVerdictService.buildVerdictMaps`.

#[derive(Default)]
pub struct VerdictMaps {
    manual: HashSet<String>,
    negative: HashMap<String, HashSet<String>>,
    owner_tokens: HashMap<String, Vec<String>>,
    muted: HashMap<String, HashSet<String>>,
}

/// `targetTokens`.
fn target_tokens(person: Option<&str>, space_person: Option<&str>, identity: Option<&str>) -> Vec<String> {
    let mut tokens = Vec::new();
    if let Some(identity) = identity.filter(|v| !v.is_empty()) {
        tokens.push(format!("identity:{identity}"));
    }
    if let Some(person) = person.filter(|v| !v.is_empty()) {
        tokens.push(format!("person:{person}"));
    }
    if let Some(space_person) = space_person.filter(|v| !v.is_empty()) {
        tokens.push(format!("space-person:{space_person}"));
    }
    tokens
}

fn unique(ids: &[String]) -> Vec<String> {
    ids.iter().cloned().collect::<IndexSet<_>>().into_iter().collect()
}

async fn verdict_maps(
    state: &AppState,
    faces: &[String],
    people: &[String],
    owners: &[String],
) -> anyhow::Result<VerdictMaps> {
    let (faces, owners) = (unique(faces), unique(owners));
    let mut maps = VerdictMaps::default();
    if !faces.is_empty() {
        let mut p = Params::default();
        let ids = p.uuids(&faces);
        for row in db::rows(state, &format!(r#"select "assetFaceId" from "face_identity_face" where "assetFaceId" = any({ids}) and "source" = 'manual'"#), p.0).await? {
            maps.manual.insert(row["assetFaceId"].as_str().unwrap_or_default().to_owned());
        }
        let mut p = Params::default();
        let ids = p.uuids(&faces);
        let query = format!(
            r#"select "assetFaceId", "personGroupId", "spacePersonId", "identityId" from "face_person_verdict" where "assetFaceId" = any({ids}) and "status" in ('rejected', 'ignored')"#
        );
        for row in db::rows(state, &query, p.0).await? {
            let tokens =
                target_tokens(row["personGroupId"].as_str(), row["spacePersonId"].as_str(), row["identityId"].as_str());
            maps.negative.entry(row["assetFaceId"].as_str().unwrap_or_default().to_owned()).or_default().extend(tokens);
        }
    }
    if !owners.is_empty() {
        maps.owner_tokens = person_tokens(state, &owners).await?;
    }
    if !people.is_empty() {
        let mut p = Params::default();
        let ids = p.uuids(people);
        let query = format!(
            r#"select "personGroupId", "suspectedOwnerIds" from "face_repair_decline" where "type" = 'person' and "personGroupId" = any({ids})"#
        );
        for row in db::rows(state, &query, p.0).await? {
            if let Some(person) = row["personGroupId"].as_str() {
                let owners = row["suspectedOwnerIds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned));
                maps.muted.insert(person.to_owned(), owners.collect());
            }
        }
    }
    Ok(maps)
}

/// `getPersonVerdictTokens`.
async fn person_tokens(state: &AppState, people: &[String]) -> anyhow::Result<HashMap<String, Vec<String>>> {
    let mut p = Params::default();
    let ids = p.uuids(people);
    let rows = db::rows(
        state,
        &format!(
            r#"select "personGroupId", {} as "identityId" from "person" where "personGroupId" = any({ids})"#,
            imora_core::person_sidecar::identity_id(r#""person""#)
        ),
        p.0,
    )
    .await?;
    Ok(rows
        .iter()
        .map(|row| {
            let person = row["personGroupId"].as_str().unwrap_or_default();
            (person.to_owned(), target_tokens(Some(person), None, row["identityId"].as_str()))
        })
        .collect())
}

#[derive(Clone, Debug)]
pub struct Flagged {
    face: String,
    current: String,
    owner: String,
    lock: Option<bool>,
}

/// `isSettledForOwner`.
fn settled(face: &Flagged, maps: &VerdictMaps) -> bool {
    if maps.manual.contains(&face.face) {
        return true;
    }
    let Some(negatives) = maps.negative.get(&face.face).filter(|n| !n.is_empty()) else {
        return false;
    };
    let fallback = vec![format!("person:{}", face.owner)];
    maps.owner_tokens.get(&face.owner).unwrap_or(&fallback).iter().any(|token| negatives.contains(token))
}

/// `applyVerdictFilters`: settled faces drop, a muted person with no new owner is emptied.
fn apply_verdicts(flagged: &mut IndexMap<String, Vec<Flagged>>, maps: &VerdictMaps) {
    for (person, faces) in flagged.iter_mut() {
        let kept: Vec<Flagged> = faces.iter().filter(|face| !settled(face, maps)).cloned().collect();
        if let Some(fingerprint) = maps.muted.get(person)
            && !kept.is_empty()
            && kept.iter().all(|face| fingerprint.contains(&face.owner))
        {
            faces.clear();
            continue;
        }
        *faces = kept;
    }
}

// the plan, `buildRepairPlan`.

#[derive(Default, Clone)]
struct Tally {
    own_count: i64,
    top_other: Option<String>,
    top_other_count: i64,
    top_other_nearest: Option<f64>,
}

/// `tallyReattribution`: votes of the nearest faces per person.
fn tally(current: &str, neighbors: &[(Option<String>, f64)]) -> Tally {
    let mut by_person: IndexMap<String, (i64, f64)> = IndexMap::new();
    for (person, distance) in neighbors {
        let Some(person) = person else { continue };
        let entry = by_person.entry(person.clone()).or_insert((0, *distance));
        entry.0 += 1;
        entry.1 = entry.1.min(*distance);
    }
    let mut result = Tally::default();
    for (person, (count, nearest)) in &by_person {
        if person == current {
            continue;
        }
        let wins = *count > result.top_other_count
            || (*count == result.top_other_count && *nearest < result.top_other_nearest.unwrap_or(f64::INFINITY))
            || (*count == result.top_other_count
                && Some(*nearest) == result.top_other_nearest
                && result.top_other.as_ref().is_some_and(|top| person < top));
        if wins {
            result.top_other = Some(person.clone());
            result.top_other_count = *count;
            result.top_other_nearest = Some(*nearest);
        }
    }
    result.own_count = by_person.get(current).map_or(0, |(count, _)| *count);
    result
}

#[derive(Clone, Copy)]
struct FlagParams {
    min_faces: i64,
    vote_margin: i64,
    max_attribution_distance: f64,
}

/// `decideReattribution`.
fn decide(tally: &Tally, params: FlagParams) -> Option<String> {
    let confident = tally.top_other.is_some()
        && tally.top_other_nearest.is_some_and(|n| n <= params.max_attribution_distance)
        && tally.top_other_count >= params.min_faces;
    if !confident {
        return None;
    }
    let flagged = tally.top_other_count - tally.own_count >= params.vote_margin || tally.own_count < params.min_faces;
    flagged.then(|| tally.top_other.clone().unwrap_or_default())
}

/// a person of the plan: id, eligible faces, flagged faces and their share.
type PersonTally = (String, i64, i64, f64);

struct Plan {
    to_repair: Vec<Flagged>,
    review_only: Vec<(Flagged, &'static str)>,
    review_only_persons: IndexSet<String>,
    unattributable: usize,
    per_person: Vec<PersonTally>,
}

impl Plan {
    fn repair(to_repair: Vec<Flagged>) -> Self {
        Self {
            to_repair,
            review_only: Vec::new(),
            review_only_persons: IndexSet::new(),
            unattributable: 0,
            per_person: Vec::new(),
        }
    }
}

struct PlanOptions<'a> {
    owner: Option<&'a str>,
    max_distance: f64,
    vote_window: i64,
    max_flagged_fraction: f64,
    flag: FlagParams,
}

const ELIGIBLE_FROM: &str = r#"from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "face_search" on "face_search"."faceId" = "asset_face"."id" where "asset_face"."personGroupId" is not null and "asset_face"."sourceType" = 'machine-learning' and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and "asset"."deletedAt" is null and "asset"."visibility" in ('archive', 'timeline')"#;

/// `getEligibleFacePage`.
async fn eligible_page(
    state: &AppState,
    owner: Option<&str>,
    person: Option<&str>,
    after: Option<&str>,
) -> anyhow::Result<Vec<Value>> {
    let mut p = Params::default();
    let mut filters = String::new();
    if let Some(owner) = owner {
        filters += &format!(r#" and "asset"."ownerId" = {}::uuid"#, p.push(owner));
    }
    if let Some(person) = person {
        filters += &format!(r#" and "asset_face"."personGroupId" = {}::uuid"#, p.push(person));
    }
    if let Some(after) = after {
        filters += &format!(r#" and "asset_face"."id" > {}::uuid"#, p.push(after));
    }
    let query = format!(
        r#"select "asset_face"."id" as "assetFaceId", "asset_face"."personGroupId" as "personGroupId", "asset"."ownerId" as "ownerId", face_search.embedding::text as "embedding" {ELIGIBLE_FROM}{filters} order by "asset_face"."id" limit {SCAN_PAGE_SIZE}"#
    );
    db::rows(state, &query, p.0).await
}

/// `countEligibleFaces`.
async fn count_eligible(state: &AppState, owner: Option<&str>, person: Option<&str>) -> anyhow::Result<i64> {
    let mut p = Params::default();
    let mut filters = String::new();
    if let Some(owner) = owner {
        filters += &format!(r#" and "asset"."ownerId" = {}::uuid"#, p.push(owner));
    }
    if let Some(person) = person {
        filters += &format!(r#" and "asset_face"."personGroupId" = {}::uuid"#, p.push(person));
    }
    let rows = db::rows(state, &format!(r#"select count(*) as "count" {ELIGIBLE_FROM}{filters}"#), p.0).await?;
    Ok(rows.first().and_then(|r| r["count"].as_i64()).unwrap_or(0))
}

/// `findReattributionCandidates` then the plan, with `progress` after every face.
async fn build_plan(
    state: &AppState,
    options: &PlanOptions<'_>,
    mut progress: impl FnMut(i64) -> futures_util::future::BoxFuture<'static, ()>,
) -> anyhow::Result<Plan> {
    let mut eligible: IndexMap<String, i64> = IndexMap::new();
    let mut flagged: IndexMap<String, Vec<Flagged>> = IndexMap::new();
    let mut unattributable = 0;
    let mut scanned = 0;
    let mut after: Option<String> = None;
    loop {
        let page = eligible_page(state, options.owner, None, after.as_deref()).await?;
        if page.is_empty() {
            break;
        }
        let candidates: Vec<anyhow::Result<(String, String, Tally)>> = futures_util::stream::iter(page.iter().cloned())
            .map(|face| async move {
                let owner = face["ownerId"].as_str().unwrap_or_default().to_owned();
                let id = face["assetFaceId"].as_str().unwrap_or_default().to_owned();
                let person = face["personGroupId"].as_str().unwrap_or_default().to_owned();
                let matches = crate::faces::search_faces(
                    state,
                    crate::faces::FaceScope::Owner(&owner),
                    face["embedding"].as_str().unwrap_or_default(),
                    options.max_distance,
                    options.vote_window,
                    crate::faces::FaceSearch {
                        has_person: Some(true),
                        visibility: Some(&["archive", "timeline"]),
                        ..Default::default()
                    },
                )
                .await?;
                let neighbors: Vec<(Option<String>, f64)> = matches
                    .iter()
                    .filter(|m| m["id"].as_str() != Some(id.as_str()))
                    .map(|m| (m["personGroupId"].as_str().map(str::to_owned), m["distance"].as_f64().unwrap_or(0.0)))
                    .collect();
                let tally = tally(&person, &neighbors);
                Ok((id, person, tally))
            })
            .buffered(SCAN_SEARCH_CONCURRENCY)
            .collect()
            .await;
        for candidate in candidates {
            let (face, person, tally) = candidate?;
            *eligible.entry(person.clone()).or_insert(0) += 1;
            match decide(&tally, options.flag) {
                Some(owner) => flagged.entry(person.clone()).or_default().push(Flagged {
                    face,
                    current: person,
                    owner,
                    lock: None,
                }),
                None => {
                    if tally.own_count < options.flag.min_faces
                        && tally.top_other.is_some()
                        && tally.top_other_nearest.is_some_and(|n| n <= options.flag.max_attribution_distance)
                    {
                        unattributable += 1;
                    }
                }
            }
            scanned += 1;
            progress(scanned).await;
        }
        after = page.last().and_then(|f| f["assetFaceId"].as_str().map(str::to_owned));
        if page.len() < SCAN_PAGE_SIZE {
            break;
        }
    }

    let all: Vec<&Flagged> = flagged.values().flatten().collect();
    let faces: Vec<String> = all.iter().map(|f| f.face.clone()).collect();
    let owners: Vec<String> = all.iter().map(|f| f.owner.clone()).collect();
    let people: Vec<String> = flagged.keys().cloned().collect();
    let maps = verdict_maps(state, &faces, &people, &owners).await?;
    apply_verdicts(&mut flagged, &maps);

    let mut review_only_persons = IndexSet::new();
    for (person, count) in &eligible {
        let flagged_count = flagged.get(person).map_or(0, Vec::len) as f64;
        if *count > 0 && flagged_count / *count as f64 > options.max_flagged_fraction {
            review_only_persons.insert(person.clone());
        }
    }
    let mut to_repair = Vec::new();
    let mut review_only = Vec::new();
    for (person, faces) in &flagged {
        if review_only_persons.contains(person) {
            review_only.extend(faces.iter().map(|f| (f.clone(), "over-cap")));
            continue;
        }
        for face in faces {
            if review_only_persons.contains(&face.owner) {
                review_only.push((face.clone(), "bad-target"));
            } else {
                to_repair.push(face.clone());
            }
        }
    }
    let per_person = eligible
        .iter()
        .map(|(person, count)| {
            let flagged_count = flagged.get(person).map_or(0, Vec::len) as i64;
            let fraction = if *count > 0 { flagged_count as f64 / *count as f64 } else { 0.0 };
            (person.clone(), *count, flagged_count, fraction)
        })
        .collect();
    Ok(Plan { to_repair, review_only, review_only_persons, unattributable, per_person })
}

/// `summarizeRepairPlan`.
fn summarize(plan: &Plan) -> Value {
    let all: Vec<&Flagged> = plan.to_repair.iter().chain(plan.review_only.iter().map(|(f, _)| f)).collect();
    let mut owners: IndexMap<&str, IndexMap<&str, i64>> = IndexMap::new();
    for face in &all {
        *owners.entry(face.current.as_str()).or_default().entry(face.owner.as_str()).or_insert(0) += 1;
    }
    let persons: Vec<Value> = plan
        .per_person
        .iter()
        .filter(|(_, _, flagged, _)| *flagged > 0)
        .map(|(person, eligible, flagged, fraction)| {
            let suspected: Vec<Value> = owners
                .get(person.as_str())
                .map(|o| o.iter().map(|(owner, count)| json!({ "ownerPersonId": owner, "count": count })).collect())
                .unwrap_or_default();
            json!({
                "personId": person,
                "eligible": eligible,
                "flagged": flagged,
                "flaggedFraction": number(*fraction),
                "reviewOnly": plan.review_only_persons.contains(person),
                "suspectedOwners": suspected})
        })
        .collect();
    let over_cap = plan.review_only.iter().filter(|(_, reason)| *reason == "over-cap").count();
    let bad_target = plan.review_only.iter().filter(|(_, reason)| *reason == "bad-target").count();
    json!({
        "totals": {
            "eligibleFaces": plan.per_person.iter().map(|p| p.1).sum::<i64>(),
            "flaggedFaces": all.len(),
            "toRepair": plan.to_repair.len(),
            "reviewOnlyFaces": plan.review_only.len(),
            "reviewOnlyPersons": plan.review_only_persons.len(),
            "affectedPersons": persons.len(),
            "reviewOnlyByReason": { "overCap": over_cap, "badTarget": bad_target, "unAttributable": plan.unattributable }},
        "persons": persons})
}

// moving faces, `executeRepair`.

/// a person of the group exists, whoever owns it.
async fn group_exists(state: &AppState, group: &str) -> anyhow::Result<bool> {
    let rows = db::rows(
        state,
        r#"select 1 as "one" from "person" where "person"."personGroupId" = $1::uuid limit 1"#,
        vec![group.into()],
    )
    .await?;
    Ok(!rows.is_empty())
}

/// the people the admin pages show for groups: a group of several owners shows its oldest person, the one the
/// group was made for, since the scan and its declines are kept per group.
const GROUP_PEOPLE: &str = r#"select distinct on ("person"."personGroupId") "person"."personGroupId" as "id", "person"."ownerId", "person"."name", "person"."faceAssetId" from "person""#;
const GROUP_PEOPLE_ORDER: &str = r#" order by "person"."personGroupId", "person"."createdAt", "person"."ownerId""#;

struct Execution {
    moved: usize,
    skipped: usize,
    moved_ids: Vec<String>,
}

async fn execute(state: &AppState, plan: &Plan) -> anyhow::Result<Execution> {
    let mut routes: IndexMap<(String, String, bool), Vec<String>> = IndexMap::new();
    for face in &plan.to_repair {
        let lock = face.lock.unwrap_or(true);
        routes.entry((face.current.clone(), face.owner.clone(), lock)).or_default().push(face.face.clone());
    }
    let (mut moved, mut skipped, mut moved_ids) = (0, 0, Vec::new());
    let mut affected: IndexSet<String> = IndexSet::new();
    for ((from, to, lock), faces) in routes {
        let ids = reattribute(state, &from, &to, &faces, if lock { "manual" } else { "owner-person" }).await?;
        skipped += faces.len() - ids.len();
        if ids.is_empty() {
            continue;
        }
        moved += ids.len();
        moved_ids.extend(ids);
        affected.insert(from);
        affected.insert(to);
    }
    if !affected.is_empty() {
        repoint(state, &affected.into_iter().collect::<Vec<_>>()).await?;
    }
    Ok(Execution { moved, skipped, moved_ids })
}

/// the move and its identity bookkeeping in one transaction, like gallery. a face only moves when the owner of
/// its asset has a person in both groups, so one owner's faces never land on another owner's person.
async fn reattribute(
    state: &AppState,
    from: &str,
    to: &str,
    faces: &[String],
    source: &str,
) -> anyhow::Result<Vec<String>> {
    let mut connection = state.db();
    let mut tx = connection.transaction().await?;
    let mut moved = Vec::new();
    for chunk in faces.chunks(1000) {
        let mut sql = imora_core::db::raw::Sql::default();
        let (to_param, ids, from_param) =
            (sql.param(to), sql.param(format!("{{{}}}", chunk.join(","))), sql.param(from));
        sql.push(&format!(
            r#"update "asset_face" set "personGroupId" = {to_param}::uuid where "id" = any({ids}::uuid[]) and "personGroupId" = {from_param}::uuid and "sourceType" = 'machine-learning' and "deletedAt" is null and "isVisible" = true and exists (select from "person" where "person"."personGroupId" = {from_param}::uuid and "person"."ownerId" = "asset_face"."ownerId") and exists (select from "person" where "person"."personGroupId" = {to_param}::uuid and "person"."ownerId" = "asset_face"."ownerId") returning "id""#
        ));
        moved.extend(
            sql.uuids_column(&mut tx).await.map_err(|e| anyhow::anyhow!("{e:?}"))?.into_iter().map(|id| id.to_string()),
        );
    }
    if !moved.is_empty() {
        let group: Uuid = to.parse()?;
        let identity = crate::edit::ensure_identity(&mut tx, group).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
        replace_identities(&mut tx, &moved, &identity.to_string(), source, None).await?;
        drain_pending(&mut tx, &moved).await?;
        clear_negative(&mut tx, to, &identity.to_string(), &moved).await?;
    }
    tx.commit().await?;
    Ok(moved)
}

async fn run(
    tx: &mut dyn imora_core::db::Executor,
    statement: &str,
    params: Vec<String>,
) -> anyhow::Result<Vec<Vec<Option<String>>>> {
    let mut sql = imora_core::db::raw::Sql::default();
    for param in params {
        sql.param(param);
    }
    sql.push(statement);
    sql.try_text_rows(tx).await.map_err(|e| anyhow::anyhow!(e))
}

/// `replaceFaceIdentities`, only faces still on `require` when set.
pub(crate) async fn replace_identities(
    tx: &mut dyn imora_core::db::Executor,
    faces: &[String],
    identity: &str,
    source: &str,
    require: Option<&str>,
) -> anyhow::Result<Vec<String>> {
    let mut written = Vec::new();
    for chunk in unique(faces).chunks(1000) {
        let mut chunk: Vec<String> = chunk.to_vec();
        if let Some(person) = require {
            let rows = run(
                tx,
                r#"select "id"::text from "asset_face" where "id" = any($1::uuid[]) and "personGroupId" = $2::uuid"#,
                vec![format!("{{{}}}", chunk.join(",")), person.into()],
            )
            .await?;
            let still: HashSet<String> = rows.into_iter().filter_map(|r| r.into_iter().next().flatten()).collect();
            chunk.retain(|id| still.contains(id));
            if chunk.is_empty() {
                continue;
            }
        }
        run(
            tx,
            r#"insert into "face_identity_face" ("assetFaceId", "identityId", "source", "confidence") select unnest($1::uuid[]), $2::uuid, $3, null on conflict ("assetFaceId") do update set "identityId" = $2::uuid, "source" = $3, "confidence" = null"#,
            vec![format!("{{{}}}", chunk.join(",")), identity.into(), source.into()],
        )
        .await?;
        written.extend(chunk);
    }
    Ok(written)
}

/// `drainPendingForFaces`.
pub(crate) async fn drain_pending(tx: &mut dyn imora_core::db::Executor, faces: &[String]) -> anyhow::Result<()> {
    run(
        tx,
        r#"delete from "face_person_verdict" where "assetFaceId" = any($1::uuid[]) and "status" = 'pending'"#,
        vec![format!("{{{}}}", faces.join(","))],
    )
    .await?;
    Ok(())
}

/// `clearNegativeForTarget`.
pub(crate) async fn clear_negative(
    tx: &mut dyn imora_core::db::Executor,
    person: &str,
    identity: &str,
    faces: &[String],
) -> anyhow::Result<()> {
    run(
        tx,
        r#"delete from "face_person_verdict" where "assetFaceId" = any($1::uuid[]) and "status" in ('rejected', 'ignored') and ("face_person_verdict"."personGroupId" = $2::uuid or "face_person_verdict"."identityId" = $3::uuid)"#,
        vec![format!("{{{}}}", faces.join(",")), person.into(), identity.into()],
    )
    .await?;
    Ok(())
}

/// `reconcileRepresentativeFaces`, then a new portrait for each person whose face moved.
async fn repoint(state: &AppState, people: &[String]) -> anyhow::Result<()> {
    let mut p = Params::default();
    let ids = p.uuids(people);
    let statement = format!(
        r#"update "person" set "faceAssetId" = (select "remaining"."id" from "asset_face" as "remaining" inner join "asset" on "asset"."id" = "remaining"."assetId" where "remaining"."personGroupId" = "person"."personGroupId" and "remaining"."deletedAt" is null and "remaining"."isVisible" = true and "asset"."deletedAt" is null order by "remaining"."ownerId" = "person"."ownerId" desc limit 1) where "person"."personGroupId" = any({ids}) and ("person"."faceAssetId" is null or not exists (select 1 as "one" from "asset_face" as "current" where "current"."id" = "person"."faceAssetId" and "current"."personGroupId" = "person"."personGroupId")) and ("person"."faceAssetId" is not null or exists (select 1 as "one" from "asset_face" as "candidate" inner join "asset" on "asset"."id" = "candidate"."assetId" where "candidate"."personGroupId" = "person"."personGroupId" and "candidate"."deletedAt" is null and "candidate"."isVisible" = true and "asset"."deletedAt" is null)) returning "person"."personGroupId" as "id", "person"."ownerId" as "ownerId""#
    );
    let rows = db::returning(state, &statement, p.0).await?;
    let jobs: Vec<JobItem> = rows
        .iter()
        .map(|row| {
            JobItem::new("PersonGenerateThumbnail", json!({ "ownerId": row["ownerId"], "personGroupId": row["id"] }))
        })
        .collect();
    if !jobs.is_empty() {
        state.jobs.queue_all(jobs).await?;
    }
    Ok(())
}

// the scan, `runScan` and the scan repository.

pub struct Settings {
    pub max_distance: f64,
    pub min_faces: i64,
}

async fn recognition(state: &AppState) -> anyhow::Result<Settings> {
    let config = db::config(state).await?;
    let recognition = &config["machineLearning"]["facialRecognition"];
    Ok(Settings {
        max_distance: recognition["maxDistance"].as_f64().unwrap_or(0.5),
        min_faces: recognition["minFaces"].as_i64().unwrap_or(3),
    })
}

/// `jobRepository.isActive(QueueName.FacialRecognition)`.
async fn recognition_active(state: &AppState) -> anyhow::Result<bool> {
    let queue = state.jobs.queue_handle("facialRecognition").await?;
    let counts = queue.counts(&["active"]).await?;
    Ok(counts.iter().any(|(_, n)| *n > 0))
}

const SCAN_COLUMNS: &str = r#""id", "status", "requestedBy", "params", "totals", "persons", "progress", "error""#;

fn scan_select() -> String {
    format!(
        r#"select {SCAN_COLUMNS}, {} as "startedAt", {} as "finishedAt", {} as "createdAt" from "face_repair_scan""#,
        iso_sql(r#""startedAt""#),
        iso_sql(r#""finishedAt""#),
        iso_sql(r#""createdAt""#)
    )
}

async fn latest_scan(state: &AppState) -> anyhow::Result<Option<Value>> {
    let query = format!(r#"{} order by "face_repair_scan"."createdAt" desc limit 1"#, scan_select());
    Ok(db::rows(state, &query, vec![]).await?.into_iter().next())
}

/// `failStaleScans`.
async fn fail_stale(state: &AppState) -> anyhow::Result<()> {
    let cutoff = jiff::Timestamp::now() - jiff::SignedDuration::from_millis(STALE_SCAN_TIMEOUT_MS);
    db::execute(
        state,
        r#"update "face_repair_scan" set "status" = 'failed', "error" = 'Scan timed out: the worker stopped reporting progress (it may have crashed or been restarted)', "finishedAt" = $1::timestamptz where "status" in ('pending', 'running') and coalesce((progress->>'heartbeatAt')::timestamptz, "startedAt", "createdAt") < $2::timestamptz"#,
        vec![js::iso(jiff::Timestamp::now()), js::iso(cutoff)],
    )
    .await?;
    Ok(())
}

async fn update_progress(state: &AppState, scan: &str, scanned: i64, total: i64) -> anyhow::Result<()> {
    let progress = json!({ "scanned": scanned, "total": total, "heartbeatAt": js::iso(jiff::Timestamp::now()) });
    db::execute(
        state,
        r#"update "face_repair_scan" set "progress" = $1::jsonb where "id" = $2::uuid"#,
        vec![progress.to_string(), scan.into()],
    )
    .await?;
    Ok(())
}

/// `POST /admin/face-repair/scan`.
pub async fn trigger_scan(state: &AppState, requested_by: Uuid, overrides: Option<ScanParams>) -> ApiResult<Value> {
    if recognition_active(state).await.map_err(internal)? {
        return Err(ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "Refusing to scan while facial recognition is active",
        ));
    }
    fail_stale(state).await.map_err(internal)?;
    let settings = recognition(state).await.map_err(internal)?;
    let o = overrides.unwrap_or_default();
    let params = json!({
        "maxDistance": number(o.max_distance.unwrap_or(settings.max_distance)),
        "minFaces": o.min_faces.unwrap_or(settings.min_faces),
        "voteWindow": o.vote_window.unwrap_or(DEFAULT_VOTE_WINDOW),
        "voteMargin": o.vote_margin.unwrap_or(DEFAULT_VOTE_MARGIN),
        "maxAttributionDistance": number(o.max_attribution_distance.unwrap_or(DEFAULT_MAX_ATTRIBUTION_DISTANCE)),
        "maxFlaggedFraction": number(o.max_flagged_fraction.unwrap_or(DEFAULT_MAX_FLAGGED_FRACTION)),
        "largeClusterThreshold": o.large_cluster_threshold.unwrap_or(DEFAULT_LARGE_CLUSTER_THRESHOLD)});
    let in_flight =
        db::rows(state, r#"select "id" from "face_repair_scan" where "status" in ('pending', 'running')"#, vec![])
            .await
            .map_err(internal)?;
    let conflict = || ApiError::new(axum::http::StatusCode::CONFLICT, "A face-repair scan is already in progress");
    if !in_flight.is_empty() {
        return Err(conflict());
    }
    let created = db::returning(
        state,
        r#"insert into "face_repair_scan" ("status", "requestedBy", "params") values ('pending', $1::uuid, $2::jsonb) returning "id""#,
        vec![requested_by.to_string(), params.to_string()],
    )
    .await;
    let created = match created {
        Ok(rows) => rows,
        Err(error) if error.to_string().contains("face_repair_scan_in_flight_uq") => return Err(conflict()),
        Err(error) => return Err(internal(error)),
    };
    let id = created.first().and_then(|r| r["id"].as_str()).unwrap_or_default().to_owned();
    state.jobs.queue(JobItem::new("FaceRepairScan", json!({ "scanId": id }))).await.map_err(internal)?;
    Ok(json!({ "scanId": id }))
}

/// `FaceRepairScan`, on the background task queue.
pub async fn scan_job(state: AppState, data: Value) -> anyhow::Result<JobStatus> {
    let scan = data["scanId"].as_str().unwrap_or_default().to_owned();
    db::execute(
        &state,
        r#"update "face_repair_scan" set "status" = 'running', "startedAt" = $1::timestamptz where "id" = $2::uuid"#,
        vec![js::iso(jiff::Timestamp::now()), scan.clone()],
    )
    .await?;
    if let Err(error) = run_scan(&state, &scan).await {
        db::execute(
            &state,
            r#"update "face_repair_scan" set "status" = 'failed', "error" = $1, "finishedAt" = $2::timestamptz where "id" = $3::uuid"#,
            vec![format!("Error: {error}"), js::iso(jiff::Timestamp::now()), scan],
        )
        .await?;
        return Err(error);
    }
    Ok(JobStatus::Success)
}

async fn run_scan(state: &AppState, scan: &str) -> anyhow::Result<()> {
    let stored =
        db::rows(state, r#"select "params" from "face_repair_scan" where "id" = $1::uuid"#, vec![scan.into()]).await?;
    let params = stored.first().map(|r| r["params"].clone()).unwrap_or(Value::Null);
    let settings = recognition(state).await?;
    let owner = params["ownerId"].as_str().map(str::to_owned);
    let options = PlanOptions {
        owner: owner.as_deref(),
        max_distance: params["maxDistance"].as_f64().unwrap_or(settings.max_distance),
        vote_window: params["voteWindow"].as_i64().unwrap_or(DEFAULT_VOTE_WINDOW),
        max_flagged_fraction: params["maxFlaggedFraction"].as_f64().unwrap_or(DEFAULT_MAX_FLAGGED_FRACTION),
        flag: FlagParams {
            min_faces: params["minFaces"].as_i64().unwrap_or(settings.min_faces),
            vote_margin: params["voteMargin"].as_i64().unwrap_or(DEFAULT_VOTE_MARGIN),
            max_attribution_distance: params["maxAttributionDistance"]
                .as_f64()
                .unwrap_or(DEFAULT_MAX_ATTRIBUTION_DISTANCE),
        },
    };
    let large = params["largeClusterThreshold"].as_i64().unwrap_or(DEFAULT_LARGE_CLUSTER_THRESHOLD);
    let total = count_eligible(state, owner.as_deref(), None).await?;

    let reported = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));
    let plan = {
        let (progress_state, scan_id, counter) = (state.clone(), scan.to_owned(), reported.clone());
        build_plan(state, &options, move |scanned| {
            let (state, scan, reported) = (progress_state.clone(), scan_id.clone(), counter.clone());
            Box::pin(async move {
                let last = reported.load(std::sync::atomic::Ordering::SeqCst);
                if scanned - last >= SCAN_PROGRESS_INTERVAL || scanned >= total {
                    reported.store(scanned, std::sync::atomic::Ordering::SeqCst);
                    let _ = update_progress(&state, &scan, scanned, total).await;
                }
            })
        })
        .await?
    };
    let streamed: i64 = plan.per_person.iter().map(|p| p.1).sum();
    if streamed != reported.load(std::sync::atomic::Ordering::SeqCst) {
        update_progress(state, scan, streamed, total).await?;
    }

    let all: Vec<&Flagged> = plan.to_repair.iter().chain(plan.review_only.iter().map(|(f, _)| f)).collect();
    let mut owners_by_person: IndexMap<&str, Vec<&str>> = IndexMap::new();
    for face in &all {
        owners_by_person.entry(face.current.as_str()).or_default().push(face.owner.as_str());
    }
    let rows: Vec<(&PersonTally, Vec<&str>)> = plan
        .per_person
        .iter()
        .filter(|p| p.2 > 0)
        .map(|p| (p, owners_by_person.get(p.0.as_str()).cloned().unwrap_or_default()))
        .collect();
    let persons = enrich(state, &rows, &plan.review_only_persons, large).await?;
    let totals = summarize(&plan)["totals"].clone();

    db::execute(state, r#"delete from "face_repair_scan_flagged_face" where "scanId" = $1::uuid"#, vec![scan.into()])
        .await?;
    for chunk in all.chunks(1000) {
        let faces: Vec<&str> = chunk.iter().map(|f| f.face.as_str()).collect();
        let people: Vec<&str> = chunk.iter().map(|f| f.current.as_str()).collect();
        let owners: Vec<&str> = chunk.iter().map(|f| f.owner.as_str()).collect();
        db::execute(
            state,
            r#"insert into "face_repair_scan_flagged_face" ("scanId", "assetFaceId", "personGroupId", "suspectedOwnerId") select $1::uuid, unnest($2::uuid[]), unnest($3::uuid[]), unnest($4::uuid[])"#,
            vec![scan.into(), format!("{{{}}}", faces.join(",")), format!("{{{}}}", people.join(",")), format!("{{{}}}", owners.join(","))],
        )
        .await?;
    }
    db::execute(
        state,
        r#"update "face_repair_scan" set "status" = 'completed', "totals" = $1::jsonb, "persons" = $2::jsonb, "finishedAt" = $3::timestamptz where "id" = $4::uuid"#,
        vec![totals.to_string(), Value::Array(persons).to_string(), js::iso(jiff::Timestamp::now()), scan.into()],
    )
    .await?;
    db::execute(
        state,
        r#"delete from "face_repair_scan" where "id" != (select "id" from "face_repair_scan" order by "createdAt" desc limit 1)"#,
        vec![],
    )
    .await?;
    Ok(())
}

/// `enrichReportPersons` then `classifyFlaggedPerson`.
async fn enrich(
    state: &AppState,
    rows: &[(&PersonTally, Vec<&str>)],
    review_only: &IndexSet<String>,
    large: i64,
) -> anyhow::Result<Vec<Value>> {
    let ids: Vec<String> = unique(
        &rows
            .iter()
            .flat_map(|(p, owners)| std::iter::once(p.0.clone()).chain(owners.iter().map(|o| (*o).to_owned())))
            .collect::<Vec<_>>(),
    );
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut p = Params::default();
    let list = p.uuids(&ids);
    let people =
        db::rows(state, &format!(r#"{GROUP_PEOPLE} where "personGroupId" = any({list}){GROUP_PEOPLE_ORDER}"#), p.0)
            .await?;
    let by_id: HashMap<&str, &Value> = people.iter().map(|p| (p["id"].as_str().unwrap_or_default(), p)).collect();
    let name = |id: &str| by_id.get(id).and_then(|p| p["name"].as_str()).filter(|n| !n.is_empty()).map(str::to_owned);
    let thumb = |id: &str| by_id.get(id).map(|p| p["faceAssetId"].clone()).unwrap_or(Value::Null);
    Ok(rows
        .iter()
        .map(|((person, eligible, flagged, fraction), owners)| {
            let mut counts: IndexMap<&str, i64> = IndexMap::new();
            for owner in owners {
                *counts.entry(owner).or_insert(0) += 1;
            }
            let person_name = name(person);
            // `classifyFlaggedPerson`.
            let mut reasons = Vec::new();
            if review_only.contains(person) {
                reasons.push("over-cap");
            }
            if person_name.as_deref().is_some_and(|n| !n.trim().is_empty()) {
                reasons.push("named");
            }
            if *eligible > large {
                reasons.push("large-cluster");
            }
            if counts.len() > 1 {
                reasons.push("multiple-owners");
            }
            if counts.keys().any(|owner| review_only.contains(*owner)) {
                reasons.push("bad-target");
            }
            json!({
                "personGroupId": person,
                "ownerId": by_id.get(person.as_str()).and_then(|p| p["ownerId"].as_str()).unwrap_or(""),
                "personName": person_name,
                "faceCount": eligible,
                "thumbnailFaceId": thumb(person),
                "eligible": eligible,
                "flagged": flagged,
                "flaggedFraction": number(*fraction),
                "suspectedOwners": counts.iter().map(|(owner, count)| json!({ "ownerPersonId": owner, "ownerName": name(owner), "thumbnailFaceId": thumb(owner), "count": count })).collect::<Vec<_>>(),
                "recommendation": if reasons.is_empty() { "confident" } else { "review-first" },
                "reviewReasons": reasons})
        })
        .collect())
}

/// `GET /admin/face-repair/scan/latest`, with current names and the faces still flagged.
pub async fn latest(state: &AppState) -> ApiResult<Option<Value>> {
    fail_stale(state).await.map_err(internal)?;
    let Some(mut scan) = latest_scan(state).await.map_err(internal)? else {
        return Ok(None);
    };
    let persons = scan["persons"].as_array().cloned().unwrap_or_default();
    if !persons.is_empty() {
        let named = with_current_names(state, persons).await.map_err(internal)?;
        let live = with_live_counts(state, scan["id"].as_str().unwrap_or_default(), named).await.map_err(internal)?;
        scan["persons"] = Value::Array(live);
    }
    let persons: Vec<Value> = scan["persons"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|mut person| {
            let id = person["personGroupId"].clone();
            person.as_object_mut().map(|o| o.insert("personId".into(), id));
            person
        })
        .collect();
    scan["persons"] = Value::Array(persons);
    Ok(Some(scan))
}

fn set(object: &mut Value, key: &str, value: Value) {
    if let Some(map) = object.as_object_mut() {
        map.insert(key.into(), value);
    }
}

/// `withCurrentNames`.
async fn with_current_names(state: &AppState, persons: Vec<Value>) -> anyhow::Result<Vec<Value>> {
    let ids: Vec<String> = unique(
        &persons
            .iter()
            .flat_map(|p| {
                std::iter::once(p["personGroupId"].as_str().unwrap_or_default().to_owned()).chain(
                    p["suspectedOwners"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|o| o["ownerPersonId"].as_str().unwrap_or_default().to_owned()),
                )
            })
            .collect::<Vec<_>>(),
    );
    let mut p = Params::default();
    let list = p.uuids(&ids);
    let rows = db::rows(
        state,
        &format!(
            r#"select distinct on ("person"."personGroupId") "person"."personGroupId" as "id", "person"."name" as "name", "person"."faceAssetId" as "faceAssetId", (select count("asset_face"."id") from "asset_face" where "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true) as "faceCount" from "person" where "person"."personGroupId" = any({list}){GROUP_PEOPLE_ORDER}"#
        ),
        p.0,
    )
    .await?;
    let by_id: HashMap<&str, &Value> = rows.iter().map(|r| (r["id"].as_str().unwrap_or_default(), r)).collect();
    let name = |id: &str| {
        by_id
            .get(id)
            .and_then(|r| r["name"].as_str())
            .filter(|n| !n.is_empty())
            .map(|n| json!(n))
            .unwrap_or(Value::Null)
    };
    let thumb = |id: &str| by_id.get(id).map(|r| r["faceAssetId"].clone()).unwrap_or(Value::Null);
    let count = |id: &str| by_id.get(id).and_then(|r| r["faceCount"].as_i64()).unwrap_or(0);
    Ok(persons
        .into_iter()
        .map(|mut person| {
            let id = person["personGroupId"].as_str().unwrap_or_default().to_owned();
            let person_name = name(&id);
            let named = !person_name.is_null();
            let mut reasons = person["reviewReasons"].as_array().cloned().unwrap_or_default();
            if named && !reasons.contains(&json!("named")) {
                reasons.insert(0, json!("named"));
            }
            let face_count =
                if by_id.contains_key(id.as_str()) { json!(count(&id)) } else { person["faceCount"].clone() };
            let recommendation = if named { json!("review-first") } else { person["recommendation"].clone() };
            let owners: Vec<Value> = person["suspectedOwners"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|mut owner| {
                    let owner_id = owner["ownerPersonId"].as_str().unwrap_or_default().to_owned();
                    set(&mut owner, "ownerName", name(&owner_id));
                    set(&mut owner, "thumbnailFaceId", thumb(&owner_id));
                    set(&mut owner, "ownerFaceCount", json!(count(&owner_id)));
                    set(&mut owner, "ownerMissing", json!(!by_id.contains_key(owner_id.as_str())));
                    owner
                })
                .collect();
            set(&mut person, "personName", person_name);
            set(&mut person, "thumbnailFaceId", thumb(&id));
            set(&mut person, "faceCount", face_count);
            set(&mut person, "recommendation", recommendation);
            set(&mut person, "reviewReasons", Value::Array(reasons));
            set(&mut person, "suspectedOwners", Value::Array(owners));
            person
        })
        .collect())
}

/// `getScanFlaggedFacesForPersons`.
async fn stored_flagged(state: &AppState, scan: &str, people: &[String]) -> anyhow::Result<Vec<Flagged>> {
    if people.is_empty() {
        return Ok(Vec::new());
    }
    let mut p = Params::default();
    let scan = p.push(scan);
    let list = p.uuids(people);
    let rows = db::rows(
        state,
        &format!(
            r#"select "ff"."assetFaceId" as "assetFaceId", "ff"."personGroupId" as "personGroupId", "ff"."suspectedOwnerId" as "suspectedOwnerId" from "face_repair_scan_flagged_face" as "ff" inner join "asset_face" on "asset_face"."id" = "ff"."assetFaceId" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "face_search" on "face_search"."faceId" = "asset_face"."id" where "ff"."scanId" = {scan}::uuid and "ff"."personGroupId" = any({list}) and "asset_face"."personGroupId" = "ff"."personGroupId" and "asset_face"."sourceType" = 'machine-learning' and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and "asset"."deletedAt" is null and "asset"."visibility" in ('archive', 'timeline') order by "ff"."assetFaceId""#
        ),
        p.0,
    )
    .await?;
    Ok(rows
        .iter()
        .map(|r| Flagged {
            face: r["assetFaceId"].as_str().unwrap_or_default().into(),
            current: r["personGroupId"].as_str().unwrap_or_default().into(),
            owner: r["suspectedOwnerId"].as_str().unwrap_or_default().into(),
            lock: None,
        })
        .collect())
}

/// `withLiveFlaggedCounts`: verdicts given since the scan settle faces, empty persons drop.
async fn with_live_counts(state: &AppState, scan: &str, persons: Vec<Value>) -> anyhow::Result<Vec<Value>> {
    let ids: Vec<String> = persons.iter().map(|p| p["personGroupId"].as_str().unwrap_or_default().to_owned()).collect();
    let stored = stored_flagged(state, scan, &ids).await?;
    let faces: Vec<String> = stored.iter().map(|f| f.face.clone()).collect();
    let owners: Vec<String> = stored.iter().map(|f| f.owner.clone()).collect();
    let maps = verdict_maps(state, &faces, &ids, &owners).await?;
    let mut by_person: IndexMap<String, Vec<Flagged>> = ids.iter().map(|id| (id.clone(), Vec::new())).collect();
    for face in stored {
        if let Some(list) = by_person.get_mut(&face.current) {
            list.push(face);
        }
    }
    apply_verdicts(&mut by_person, &maps);
    Ok(persons
        .into_iter()
        .filter_map(|mut person| {
            let id = person["personGroupId"].as_str().unwrap_or_default().to_owned();
            let surviving = by_person.get(&id).cloned().unwrap_or_default();
            let mut counts: HashMap<&str, i64> = HashMap::new();
            for face in &surviving {
                *counts.entry(face.owner.as_str()).or_insert(0) += 1;
            }
            let eligible = person["eligible"].as_f64().unwrap_or(0.0);
            let fraction = if eligible > 0.0 { surviving.len() as f64 / eligible } else { 0.0 };
            let owners: Vec<Value> = person["suspectedOwners"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|mut owner| {
                    let count = counts.get(owner["ownerPersonId"].as_str().unwrap_or_default()).copied().unwrap_or(0);
                    set(&mut owner, "count", json!(count));
                    (count > 0).then_some(owner)
                })
                .collect();
            set(&mut person, "flagged", json!(surviving.len()));
            set(&mut person, "flaggedFraction", number(fraction));
            set(&mut person, "suspectedOwners", Value::Array(owners));
            (!surviving.is_empty()).then_some(person)
        })
        .collect())
}

/// `removePersonsFromLatestScan`.
async fn remove_from_latest(state: &AppState, people: &[String]) -> anyhow::Result<()> {
    if people.is_empty() {
        return Ok(());
    }
    let Some(latest) = latest_scan(state).await? else { return Ok(()) };
    let remove: HashSet<&String> = people.iter().collect();
    let persons: Vec<Value> = latest["persons"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| !p["personGroupId"].as_str().is_some_and(|id| remove.contains(&id.to_owned())))
        .collect();
    let mut totals = latest["totals"].clone();
    if totals.is_object() {
        set(
            &mut totals,
            "flaggedFaces",
            json!(persons.iter().map(|p| p["flagged"].as_i64().unwrap_or(0)).sum::<i64>()),
        );
        set(&mut totals, "affectedPersons", json!(persons.len()));
    }
    db::execute(
        state,
        r#"update "face_repair_scan" set "persons" = $1::jsonb, "totals" = $2::jsonb where "id" = $3::uuid"#,
        vec![Value::Array(persons).to_string(), totals.to_string(), latest["id"].as_str().unwrap_or_default().into()],
    )
    .await?;
    Ok(())
}

// the other routes.

#[derive(Default, Clone, Copy)]
pub struct ScanParams {
    pub max_distance: Option<f64>,
    pub min_faces: Option<i64>,
    pub vote_window: Option<i64>,
    pub vote_margin: Option<i64>,
    pub max_attribution_distance: Option<f64>,
    pub max_flagged_fraction: Option<f64>,
    pub large_cluster_threshold: Option<i64>,
}

pub struct RepairRequest {
    pub dry_run: bool,
    pub owner: Option<Uuid>,
    pub min_faces: Option<i64>,
    pub vote_window: Option<i64>,
    pub vote_margin: Option<i64>,
}

/// `POST /admin/face-repair`.
pub async fn run_repair(state: &AppState, request: RepairRequest) -> ApiResult<Value> {
    let settings = recognition(state).await.map_err(internal)?;
    let owner = request.owner.map(|o| o.to_string());
    let options = PlanOptions {
        owner: owner.as_deref(),
        max_distance: settings.max_distance,
        vote_window: request.vote_window.unwrap_or(DEFAULT_VOTE_WINDOW),
        max_flagged_fraction: DEFAULT_MAX_FLAGGED_FRACTION,
        flag: FlagParams {
            min_faces: request.min_faces.unwrap_or(settings.min_faces),
            vote_margin: request.vote_margin.unwrap_or(DEFAULT_VOTE_MARGIN),
            max_attribution_distance: DEFAULT_MAX_ATTRIBUTION_DISTANCE,
        },
    };
    let plan = build_plan(state, &options, |_| Box::pin(async {})).await.map_err(internal)?;
    let mut response = Map::new();
    response.insert("dryRun".into(), json!(request.dry_run));
    response.insert("mutated".into(), json!(!request.dry_run));
    response.insert("report".into(), summarize(&plan));
    if !request.dry_run {
        if recognition_active(state).await.map_err(internal)? {
            return Err(ApiError::internal(
                "Refusing to run face re-attribution repair while facial recognition is active",
            ));
        }
        let executed = execute(state, &plan).await.map_err(internal)?;
        response.insert(
            "executed".into(),
            json!({ "moved": executed.moved, "skipped": executed.skipped, "movedFaceIds": executed.moved_ids }),
        );
    }
    Ok(Value::Object(response))
}

pub async fn defaults(state: &AppState) -> ApiResult<Value> {
    let settings = recognition(state).await.map_err(internal)?;
    Ok(json!({
        "maxDistance": number(settings.max_distance),
        "minFaces": settings.min_faces,
        "maxFlaggedFraction": number(DEFAULT_MAX_FLAGGED_FRACTION)}))
}

const PHOTO_CONTEXT: &str = r#""asset_face"."boundingBoxX1", "asset_face"."boundingBoxY1", "asset_face"."boundingBoxX2", "asset_face"."boundingBoxY2", "asset_face"."imageWidth", "asset_face"."imageHeight""#;

/// `getPersonFlaggedFaces`.
pub async fn person_faces(state: &AppState, person: Uuid) -> ApiResult<Value> {
    let person = person.to_string();
    let Some(latest) = latest_scan(state).await.map_err(internal)? else {
        return Ok(json!({ "personId": person, "flaggedFaces": [] }));
    };
    let rows = db::rows(
        state,
        &format!(
            r#"select "ff"."assetFaceId" as "assetFaceId", "ff"."suspectedOwnerId" as "suspectedOwnerId", {} as "localDateTime", {PHOTO_CONTEXT} from "face_repair_scan_flagged_face" as "ff" inner join "asset_face" on "asset_face"."id" = "ff"."assetFaceId" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "face_search" on "face_search"."faceId" = "asset_face"."id" where "ff"."scanId" = $1::uuid and "ff"."personGroupId" = $2::uuid and "asset_face"."personGroupId" = $2::uuid and "asset_face"."sourceType" = 'machine-learning' and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and "asset"."deletedAt" is null and "asset"."visibility" in ('archive', 'timeline') order by "ff"."assetFaceId""#,
            iso_sql(r#""asset"."localDateTime""#)
        ),
        vec![latest["id"].as_str().unwrap_or_default().into(), person.clone()],
    )
    .await
    .map_err(internal)?;
    let faces: Vec<String> = rows.iter().map(|r| r["assetFaceId"].as_str().unwrap_or_default().to_owned()).collect();
    let owners: Vec<String> =
        rows.iter().map(|r| r["suspectedOwnerId"].as_str().unwrap_or_default().to_owned()).collect();
    let maps = verdict_maps(state, &faces, std::slice::from_ref(&person), &owners).await.map_err(internal)?;
    let mut by_person: IndexMap<String, Vec<Flagged>> = IndexMap::new();
    by_person.insert(
        person.clone(),
        rows.iter()
            .map(|r| Flagged {
                face: r["assetFaceId"].as_str().unwrap_or_default().into(),
                current: person.clone(),
                owner: r["suspectedOwnerId"].as_str().unwrap_or_default().into(),
                lock: None,
            })
            .collect(),
    );
    apply_verdicts(&mut by_person, &maps);
    let context: HashMap<&str, &Value> =
        rows.iter().map(|r| (r["assetFaceId"].as_str().unwrap_or_default(), r)).collect();
    let flagged: Vec<Value> = by_person[&person]
        .iter()
        .filter_map(|face| {
            let row = context.get(face.face.as_str())?;
            let mut out = Map::new();
            out.insert("assetFaceId".into(), json!(face.face));
            out.insert("suspectedOwnerId".into(), json!(face.owner));
            for key in [
                "localDateTime",
                "boundingBoxX1",
                "boundingBoxY1",
                "boundingBoxX2",
                "boundingBoxY2",
                "imageWidth",
                "imageHeight",
            ] {
                out.insert(key.into(), row[key].clone());
            }
            Some(Value::Object(out))
        })
        .collect();
    Ok(json!({ "personId": person, "flaggedFaces": flagged }))
}

const CLUSTER_FROM: &str = r#"from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "face_search" on "face_search"."faceId" = "asset_face"."id" where "asset_face"."personGroupId" = $1::uuid and "asset_face"."sourceType" = 'machine-learning' and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and "asset"."deletedAt" is null and "asset"."visibility" in ('archive', 'timeline')"#;

/// `getClusterFacePage`.
pub async fn cluster_faces(state: &AppState, person: Uuid, exclude: &[Uuid], page: i64, size: i64) -> ApiResult<Value> {
    let exclusion =
        if exclude.is_empty() { String::new() } else { r#" and "asset_face"."id" != all($2::uuid[])"#.to_string() };
    let mut params = vec![person.to_string()];
    if !exclude.is_empty() {
        params.push(format!("{{{}}}", exclude.iter().map(Uuid::to_string).collect::<Vec<_>>().join(",")));
    }
    let count = db::rows(state, &format!(r#"select count(*) as "count" {CLUSTER_FROM}{exclusion}"#), params.clone())
        .await
        .map_err(internal)?;
    let total = count.first().and_then(|r| r["count"].as_i64()).unwrap_or(0);
    let offset = page * size;
    let rows = db::rows(
        state,
        &format!(
            r#"select "asset_face"."id" as "assetFaceId", {} as "localDateTime", {PHOTO_CONTEXT} {CLUSTER_FROM}{exclusion} order by "asset_face"."id" limit {size} offset {offset}"#,
            iso_sql(r#""asset"."localDateTime""#)
        ),
        params,
    )
    .await
    .map_err(internal)?;
    let has_more = offset + (rows.len() as i64) < total;
    Ok(json!({ "faces": rows, "total": total, "hasMore": has_more }))
}

const PERSON_WITH_COUNT: &str = r#"from "person" left join "asset_face" on "asset_face"."personGroupId" = "person"."personGroupId" and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true"#;

/// `getPersonMetadata`.
pub async fn person_metadata(state: &AppState, person: Uuid) -> ApiResult<Value> {
    let rows = db::rows(
        state,
        &format!(
            r#"select "person"."personGroupId" as "id", "person"."name" as "name", "person"."ownerId" as "ownerId", "person"."faceAssetId" as "thumbnailFaceId", count("asset_face"."id") as "faceCount" {PERSON_WITH_COUNT} where "person"."personGroupId" = $1::uuid group by "person"."ownerId", "person"."personGroupId" order by min("person"."createdAt"), "person"."ownerId" limit 1"#
        ),
        vec![person.to_string()],
    )
    .await
    .map_err(internal)?;
    rows.into_iter().next().ok_or_else(|| ApiError::not_found_message("Person not found"))
}

/// `createDeclines`: only whole persons are muted, `faces` are accepted and ignored.
pub async fn create_declines(state: &AppState, actor: Uuid, persons: Vec<(Uuid, Vec<Uuid>)>) -> ApiResult<Value> {
    if persons.is_empty() {
        return Ok(json!({ "created": 0 }));
    }
    let people: Vec<String> = persons.iter().map(|(p, _)| p.to_string()).collect();
    let mut connection = state.db();
    let mut tx = connection.transaction().await.map_err(ApiError::internal)?;
    run(
        &mut tx,
        r#"delete from "face_repair_decline" where "type" = 'person' and "personGroupId" = any($1::uuid[])"#,
        vec![format!("{{{}}}", people.join(","))],
    )
    .await
    .map_err(internal)?;
    let mut created = 0;
    for (person, owners) in &persons {
        let owners = json!(owners.iter().map(Uuid::to_string).collect::<Vec<_>>()).to_string();
        run(
            &mut tx,
            r#"insert into "face_repair_decline" ("type", "assetFaceId", "suspectedOwnerId", "personGroupId", "suspectedOwnerIds", "declinedBy") values ('person', null, null, $1::uuid, $2::jsonb, $3::uuid) returning "id"::text"#,
            vec![person.to_string(), owners, actor.to_string()],
        )
        .await
        .map_err(internal)?;
        created += 1;
    }
    tx.commit().await.map_err(ApiError::internal)?;
    remove_from_latest(state, &people).await.map_err(internal)?;
    Ok(json!({ "created": created }))
}

/// `listDeclines`.
pub async fn list_declines(state: &AppState) -> ApiResult<Value> {
    let rows = db::rows(
        state,
        &format!(
            r#"select "id", "type", "assetFaceId", "suspectedOwnerId", "personGroupId", {} as "createdAt" from "face_repair_decline" where "type" = 'person' order by "createdAt" desc"#,
            iso_sql(r#""createdAt""#)
        ),
        vec![],
    )
    .await
    .map_err(internal)?;
    if rows.is_empty() {
        return Ok(json!({ "declines": [] }));
    }
    let ids: Vec<String> = unique(
        &rows
            .iter()
            .flat_map(|r| [r["personGroupId"].as_str(), r["suspectedOwnerId"].as_str()])
            .flatten()
            .map(str::to_owned)
            .collect::<Vec<_>>(),
    );
    let mut p = Params::default();
    let list = p.uuids(&ids);
    let people = if ids.is_empty() {
        Vec::new()
    } else {
        db::rows(state, &format!(r#"{GROUP_PEOPLE} where "personGroupId" = any({list}){GROUP_PEOPLE_ORDER}"#), p.0)
            .await
            .map_err(internal)?
    };
    let by_id: HashMap<&str, &Value> = people.iter().map(|p| (p["id"].as_str().unwrap_or_default(), p)).collect();
    let name = |id: &Value| {
        id.as_str()
            .and_then(|id| by_id.get(id))
            .and_then(|p| p["name"].as_str())
            .filter(|n| !n.is_empty())
            .map_or(Value::Null, |n| json!(n))
    };
    let thumb = |id: &Value| id.as_str().and_then(|id| by_id.get(id)).map_or(Value::Null, |p| p["faceAssetId"].clone());
    let declines: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r["id"],
                "type": r["type"],
                "assetFaceId": r["assetFaceId"],
                "suspectedOwnerId": r["suspectedOwnerId"],
                "suspectedOwnerName": name(&r["suspectedOwnerId"]),
                "suspectedOwnerThumbnailFaceId": thumb(&r["suspectedOwnerId"]),
                "personId": r["personGroupId"],
                "personName": name(&r["personGroupId"]),
                "personThumbnailFaceId": thumb(&r["personGroupId"]),
                "createdAt": r["createdAt"]})
        })
        .collect();
    Ok(json!({ "declines": declines }))
}

async fn delete_returning(state: &AppState, statement: &str, ids: &[Uuid]) -> anyhow::Result<usize> {
    let mut removed = 0;
    for chunk in ids.chunks(1000) {
        let list = format!("{{{}}}", chunk.iter().map(Uuid::to_string).collect::<Vec<_>>().join(","));
        removed += db::returning(state, statement, vec![list]).await?.len();
    }
    Ok(removed)
}

/// `removeClusterMutes`.
async fn remove_mutes(state: &AppState, ids: &[Uuid]) -> anyhow::Result<usize> {
    delete_returning(
        state,
        r#"delete from "face_repair_decline" where "id" = any($1::uuid[]) and "type" = 'person' returning "id""#,
        ids,
    )
    .await
}

pub async fn remove_declines(state: &AppState, ids: &[Uuid]) -> ApiResult<Value> {
    Ok(json!({ "removed": remove_mutes(state, ids).await.map_err(internal)? }))
}

/// `listNegativeVerdicts`.
pub async fn list_resolutions(state: &AppState, page: i64, size: i64) -> ApiResult<Value> {
    let total = db::rows(state, r#"select count(*) as "total" from "face_person_verdict" as "fpv" where "fpv"."status" in ('rejected', 'ignored')"#, vec![])
        .await
        .map_err(internal)?
        .first()
        .and_then(|r| r["total"].as_i64())
        .unwrap_or(0);
    let offset = (page - 1) * size;
    let items = db::rows(
        state,
        &format!(
            r#"select "fpv"."id" as "id", "fpv"."assetFaceId" as "assetFaceId", "fpv"."status" as "status", "fpv"."source" as "source", {} as "createdAt", "fpv"."personGroupId" as "personId", "person"."name" as "personName", "person"."faceAssetId" as "personThumbnailFaceId", "fpv"."spacePersonId" as "spacePersonId", "ssp"."name" as "spacePersonName", "ssp"."representativeFaceId" as "spacePersonThumbnailFaceId", "shared_space"."name" as "spaceName", "fpv"."actorId" as "actorId", "actor"."name" as "actorName" from "face_person_verdict" as "fpv" left join "asset_face" on "asset_face"."id" = "fpv"."assetFaceId" left join "person" on "person"."personGroupId" = "fpv"."personGroupId" and "person"."ownerId" = "asset_face"."ownerId" left join "shared_space_person" as "ssp" on "ssp"."id" = "fpv"."spacePersonId" left join "shared_space" on "shared_space"."id" = "ssp"."spaceId" left join "user" as "actor" on "actor"."id" = "fpv"."actorId" where "fpv"."status" in ('rejected', 'ignored') order by "fpv"."createdAt" desc, "fpv"."id" desc limit {size} offset {offset}"#,
            iso_sql(r#""fpv"."createdAt""#)
        ),
        vec![],
    )
    .await
    .map_err(internal)?;
    Ok(json!({ "total": total, "resolutions": items }))
}

pub async fn remove_resolutions(state: &AppState, verdicts: &[Uuid], mutes: &[Uuid]) -> ApiResult<Value> {
    let verdicts = delete_returning(
        state,
        r#"delete from "face_person_verdict" where "id" = any($1::uuid[]) and "status" in ('rejected', 'ignored') returning "id""#,
        verdicts,
    )
    .await
    .map_err(internal)?;
    let mutes = remove_mutes(state, mutes).await.map_err(internal)?;
    Ok(json!({ "removed": verdicts + mutes }))
}

/// `demoteManualFaceLinks`.
pub async fn unconfirm(state: &AppState, faces: &[Uuid]) -> ApiResult<Value> {
    let removed = delete_returning(
        state,
        r#"update "face_identity_face" set "source" = 'ml' where "assetFaceId" = any($1::uuid[]) and "source" = 'manual' returning "assetFaceId""#,
        faces,
    )
    .await
    .map_err(internal)?;
    Ok(json!({ "removed": removed }))
}

/// `searchOwnerPeople`, named people first.
pub async fn owner_people(state: &AppState, owner: Uuid, query: Option<String>, page: i64) -> ApiResult<Value> {
    let pattern = query
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(|q| format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")));
    let mut params = vec![owner.to_string()];
    let filter = match &pattern {
        Some(pattern) => {
            params.push(pattern.clone());
            r#" and "person"."name" ILIKE $2 ESCAPE '\'"#
        }
        None => "",
    };
    let total = db::rows(
        state,
        &format!(r#"select count(*) as "count" from "person" where "person"."ownerId" = $1::uuid{filter}"#),
        params.clone(),
    )
    .await
    .map_err(internal)?
    .first()
    .and_then(|r| r["count"].as_i64())
    .unwrap_or(0);
    let size = OWNER_PEOPLE_PAGE_SIZE;
    let rows = db::rows(
        state,
        &format!(
            r#"select "person"."personGroupId" as "id", "person"."name" as "name", "person"."faceAssetId" as "thumbnailFaceId", count("asset_face"."id") as "faceCount" {PERSON_WITH_COUNT} and "asset_face"."ownerId" = "person"."ownerId" where "person"."ownerId" = $1::uuid{filter} group by "person"."ownerId", "person"."personGroupId" order by NULLIF(BTRIM(person.name), '') is null asc, "person"."name" asc, "person"."personGroupId" asc limit {} offset {}"#,
            size + 1,
            page * size
        ),
        params,
    )
    .await
    .map_err(internal)?;
    let has_more = rows.len() as i64 > size;
    let people: Vec<Value> = rows
        .iter()
        .take(size as usize)
        .map(|r| json!({ "id": r["id"], "name": r["name"], "faceCount": r["faceCount"], "thumbnailFaceId": r["thumbnailFaceId"] }))
        .collect();
    Ok(json!({ "people": people, "total": total, "hasMore": has_more }))
}

/// `personRepository.createWithGroup`, the group joins the owner's cluster.
async fn create_person(state: &AppState, owner: &str, name: Option<&str>) -> anyhow::Result<String> {
    let groups = db::returning(
        state,
        r#"insert into "person_group" ("clusterGroupId") select "user"."clusterGroupId" from "user" where "user"."id" = $1::uuid returning *"#,
        vec![owner.into()],
    )
    .await?;
    let group = groups.first().and_then(|g| g["id"].as_str()).ok_or_else(|| anyhow::anyhow!("no result"))?.to_owned();
    match name {
        Some(name) => db::returning(
            state,
            r#"insert into "person" ("ownerId", "name", "personGroupId") values ($1::uuid, $2, $3::uuid) returning *"#,
            vec![owner.into(), name.into(), group.clone()],
        )
        .await?,
        None => {
            db::returning(
                state,
                r#"insert into "person" ("ownerId", "personGroupId") values ($1::uuid, $2::uuid) returning *"#,
                vec![owner.into(), group.clone()],
            )
            .await?
        }
    };
    Ok(group)
}

pub async fn create_owner_person(state: &AppState, owner: Uuid, name: String) -> ApiResult<Value> {
    Ok(json!({ "id": create_person(state, &owner.to_string(), Some(&name)).await.map_err(internal)? }))
}

async fn delete_person(state: &AppState, group: &str) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"delete from "person" where "person"."personGroupId" = $1::uuid returning "personGroupId""#,
        vec![group.into()],
    )
    .await?;
    Ok(())
}

/// the people of an emptied group nobody named, each owner's on its own.
async fn delete_unnamed(state: &AppState, group: &str) -> anyhow::Result<()> {
    db::execute(
        state,
        r#"delete from "person" where "person"."personGroupId" = $1::uuid and "person"."name" ~ '^[[:space:]]*$'"#,
        vec![group.into()],
    )
    .await?;
    Ok(())
}

/// some owner has a person in both groups.
async fn share_owner(state: &AppState, group: &str, other: &str) -> anyhow::Result<bool> {
    let rows = db::rows(
        state,
        r#"select 1 as "one" from "person" inner join "person" as "other" on "other"."ownerId" = "person"."ownerId" where "person"."personGroupId" = $1::uuid and "other"."personGroupId" = $2::uuid limit 1"#,
        vec![group.into(), other.into()],
    )
    .await?;
    Ok(!rows.is_empty())
}

async fn count_all_faces(state: &AppState, group: &str) -> anyhow::Result<i64> {
    Ok(db::rows(
        state,
        r#"select count(*) as "count" from "asset_face" where "personGroupId" = $1::uuid and "deletedAt" is null"#,
        vec![group.into()],
    )
    .await?
    .first()
    .and_then(|r| r["count"].as_i64())
    .unwrap_or(0))
}

pub struct Resolve {
    pub person: Uuid,
    pub move_to: Vec<(Uuid, Vec<Uuid>, bool)>,
    pub stay: Vec<Uuid>,
    pub lock: Vec<Uuid>,
    pub detach: Vec<Uuid>,
    pub unknown: Vec<Uuid>,
    pub entire_cluster: Option<Uuid>,
}

fn coded(message: impl Into<String>, code: &str) -> ApiError {
    ApiError::with_body(axum::http::StatusCode::BAD_REQUEST, json!({ "message": message.into(), "code": code }))
}

fn strings(ids: &[Uuid]) -> Vec<String> {
    ids.iter().map(Uuid::to_string).collect()
}

/// `resolveFaces`: every reviewed face moved, kept, locked, detached or parked.
pub async fn resolve(state: &AppState, input: Resolve, actor: Uuid) -> ApiResult<Value> {
    let person = input.person.to_string();
    let move_faces: Vec<String> = input.move_to.iter().flat_map(|(_, faces, _)| strings(faces)).collect();
    let (stay, lock, detach, unknown) =
        (strings(&input.stay), strings(&input.lock), strings(&input.detach), strings(&input.unknown));
    let any_bucket =
        !move_faces.is_empty() || !stay.is_empty() || !lock.is_empty() || !detach.is_empty() || !unknown.is_empty();
    if input.entire_cluster.is_some() && any_bucket {
        return Err(ApiError::bad_request("entireCluster cannot be combined with per-face resolution buckets"));
    }
    if !any_bucket && input.entire_cluster.is_none() {
        return Err(ApiError::bad_request("Resolve request has no faces to act on"));
    }
    let conflict = |m: &str| ApiError::new(axum::http::StatusCode::CONFLICT, m);
    if recognition_active(state).await.map_err(internal)? {
        return Err(conflict("Refusing to apply while facial recognition is active"));
    }
    fail_stale(state).await.map_err(internal)?;
    let latest = latest_scan(state).await.map_err(internal)?;
    if latest.as_ref().is_some_and(|l| matches!(l["status"].as_str(), Some("pending" | "running"))) {
        return Err(conflict("Refusing to apply while a scan is in progress"));
    }

    // `findOverlappingIds`.
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let groups: Vec<Vec<String>> = input
        .move_to
        .iter()
        .map(|(_, faces, _)| strings(faces))
        .chain([stay.clone(), lock.clone(), detach.clone(), unknown.clone()])
        .collect();
    for group in &groups {
        for id in group.iter().collect::<HashSet<_>>() {
            *seen.entry(id.as_str()).or_insert(0) += 1;
        }
    }
    if seen.values().any(|n| *n > 1) {
        return Err(ApiError::bad_request("A face cannot be resolved more than one way in the same request"));
    }

    if !input.move_to.is_empty() || input.entire_cluster.is_some() {
        if !group_exists(state, &person).await.map_err(internal)? {
            return Err(coded("Reviewed person not found", PERSON_NOT_FOUND));
        }
        let mut destinations: IndexSet<String> = input.move_to.iter().map(|(d, _, _)| d.to_string()).collect();
        if let Some(entire) = input.entire_cluster {
            destinations.insert(entire.to_string());
        }
        for destination in destinations {
            if !group_exists(state, &destination).await.map_err(internal)? {
                return Err(coded(format!("Destination person {destination} does not exist"), DESTINATION_MISSING));
            }
            if !share_owner(state, &person, &destination).await.map_err(internal)? {
                return Err(ApiError::bad_request(format!(
                    "Destination person {destination} is owned by a different user"
                )));
            }
        }
    }

    let stored = match &latest {
        Some(latest) => stored_flagged(state, latest["id"].as_str().unwrap_or_default(), std::slice::from_ref(&person))
            .await
            .map_err(internal)?,
        None => Vec::new(),
    };
    let flagged_ids: HashSet<String> = stored.iter().map(|f| f.face.clone()).collect();
    let snapshot_owner: HashMap<String, String> = stored.iter().map(|f| (f.face.clone(), f.owner.clone())).collect();
    let faces: Vec<String> = stored.iter().map(|f| f.face.clone()).collect();
    let owners: Vec<String> = stored.iter().map(|f| f.owner.clone()).collect();
    let maps = verdict_maps(state, &faces, std::slice::from_ref(&person), &owners).await.map_err(internal)?;
    let mut by_person: IndexMap<String, Vec<Flagged>> = IndexMap::new();
    by_person.insert(person.clone(), stored);
    apply_verdicts(&mut by_person, &maps);
    let resolvable: Vec<String> = by_person[&person].iter().map(|f| f.face.clone()).collect();

    if stay.iter().any(|id| !flagged_ids.contains(id)) {
        return Err(coded("Some faces are not in the flagged snapshot for this person", FACES_NOT_IN_SNAPSHOT));
    }
    if !lock.is_empty() {
        let mut p = Params::default();
        let (ids, group) = (p.uuids(&lock), p.push(&person));
        let eligible: HashSet<String> = db::rows(
            state,
            &format!(r#"select "asset_face"."id" as "assetFaceId" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "face_search" on "face_search"."faceId" = "asset_face"."id" where "asset_face"."id" = any({ids}) and "asset_face"."personGroupId" = {group}::uuid and "asset_face"."sourceType" = 'machine-learning' and "asset_face"."deletedAt" is null and "asset_face"."isVisible" = true and "asset"."deletedAt" is null and "asset"."visibility" in ('archive', 'timeline')"#),
            p.0,
        )
        .await
        .map_err(internal)?
        .iter()
        .filter_map(|r| r["assetFaceId"].as_str().map(str::to_owned))
        .collect();
        if lock.iter().any(|id| !eligible.contains(id)) {
            return Err(coded("Some faces are not eligible for this person", FACES_NOT_ELIGIBLE));
        }
    }

    let mut to_repair = Vec::new();
    let mut pre_skipped = 0;
    for (destination, faces, locked) in &input.move_to {
        let destination = destination.to_string();
        let fallback = vec![format!("person:{destination}")];
        let tokens = maps.owner_tokens.get(&destination).unwrap_or(&fallback);
        for face in strings(faces) {
            let negatives = maps.negative.get(&face);
            let declined = tokens.iter().any(|t| negatives.is_some_and(|n| n.contains(t)));
            if flagged_ids.contains(&face) && (maps.manual.contains(&face) || declined) {
                pre_skipped += 1;
            } else {
                to_repair.push(Flagged {
                    face,
                    current: person.clone(),
                    owner: destination.clone(),
                    lock: Some(*locked),
                });
            }
        }
    }
    if let Some(entire) = input.entire_cluster {
        let mut after = None;
        loop {
            let page = eligible_page(state, None, Some(&person), after.as_deref()).await.map_err(internal)?;
            for face in &page {
                to_repair.push(Flagged {
                    face: face["assetFaceId"].as_str().unwrap_or_default().into(),
                    current: person.clone(),
                    owner: entire.to_string(),
                    lock: None,
                });
            }
            after = page.last().and_then(|f| f["assetFaceId"].as_str().map(str::to_owned));
            if page.len() < SCAN_PAGE_SIZE {
                break;
            }
        }
    }
    let result = execute(state, &Plan::repair(to_repair)).await.map_err(internal)?;
    let moved: HashSet<&String> = result.moved_ids.iter().collect();
    let move_locked: usize = input
        .move_to
        .iter()
        .filter(|(_, _, locked)| *locked)
        .map(|(_, faces, _)| strings(faces).iter().filter(|id| moved.contains(id)).count())
        .sum();

    let mut declined = 0;
    if !stay.is_empty() {
        let mut live_owners: IndexSet<String> = IndexSet::new();
        for owner in stay.iter().map(|id| snapshot_owner[id].clone()).collect::<IndexSet<_>>() {
            if group_exists(state, &owner).await.map_err(internal)? {
                live_owners.insert(owner);
            }
        }
        let owner_list: Vec<String> = live_owners.iter().cloned().collect();
        let tokens = if owner_list.is_empty() {
            HashMap::new()
        } else {
            person_tokens(state, &owner_list).await.map_err(internal)?
        };
        let mut connection = state.db();
        let mut tx = connection.transaction().await.map_err(ApiError::internal)?;
        for face in &stay {
            let owner = &snapshot_owner[face];
            if !live_owners.contains(owner) {
                continue;
            }
            let identity =
                tokens.get(owner).and_then(|t| t.iter().find_map(|t| t.strip_prefix("identity:"))).map(str::to_owned);
            let identity_sql = if identity.is_some() { "$3::uuid" } else { "null" };
            let mut params = vec![owner.clone(), face.clone()];
            params.extend(identity);
            params.push(actor.to_string());
            let actor_param = format!("${}", params.len());
            let rows = run(
                &mut tx,
                &format!(r#"insert into "face_person_verdict" ("personGroupId", "assetFaceId", "identityId", "status", "source", "actorId", "distance") values ($1::uuid, $2::uuid, {identity_sql}, 'rejected', 'cleanup', {actor_param}::uuid, null) on conflict ("personGroupId", "assetFaceId") where "personGroupId" is not null do update set "status" = 'rejected', "identityId" = coalesce(excluded."identityId", "face_person_verdict"."identityId"), "source" = 'cleanup', "actorId" = {actor_param}::uuid, "updatedAt" = now() returning "id"::text"#),
                params,
            )
            .await
            .map_err(internal)?;
            declined += rows.len();
        }
        drain_pending(&mut tx, &stay).await.map_err(internal)?;
        tx.commit().await.map_err(ApiError::internal)?;
    }

    let mut locked = move_locked;
    if !lock.is_empty() {
        let mut connection = state.db();
        let mut tx = connection.transaction().await.map_err(ApiError::internal)?;
        let identity = crate::edit::ensure_identity(&mut tx, input.person).await?.to_string();
        let written = replace_identities(&mut tx, &lock, &identity, "manual", Some(&person)).await.map_err(internal)?;
        drain_pending(&mut tx, &written).await.map_err(internal)?;
        clear_negative(&mut tx, &person, &identity, &written).await.map_err(internal)?;
        tx.commit().await.map_err(ApiError::internal)?;
        locked += written.len();
    }

    let mut detached = Vec::new();
    if !detach.is_empty() {
        let mut connection = state.db();
        let mut tx = connection.transaction().await.map_err(ApiError::internal)?;
        for chunk in detach.chunks(1000) {
            let rows = run(
                &mut tx,
                r#"update "asset_face" set "personGroupId" = null, "deletedAt" = now() where "id" = any($1::uuid[]) and "personGroupId" = $2::uuid and "sourceType" = 'machine-learning' and "deletedAt" is null and "isVisible" = true returning "id"::text"#,
                vec![format!("{{{}}}", chunk.join(",")), person.clone()],
            )
            .await
            .map_err(internal)?;
            let ids: Vec<String> = rows.into_iter().filter_map(|r| r.into_iter().next().flatten()).collect();
            if !ids.is_empty() {
                run(
                    &mut tx,
                    r#"delete from "face_identity_face" where "assetFaceId" = any($1::uuid[])"#,
                    vec![format!("{{{}}}", ids.join(","))],
                )
                .await
                .map_err(internal)?;
            }
            detached.extend(ids);
        }
        if !detached.is_empty() {
            drain_pending(&mut tx, &detached).await.map_err(internal)?;
        }
        tx.commit().await.map_err(ApiError::internal)?;
        if !detached.is_empty() {
            repoint(state, std::slice::from_ref(&person)).await.map_err(internal)?;
        }
    }

    let (mut parked, mut parked_skipped) = (0, 0);
    if !unknown.is_empty() {
        if !group_exists(state, &person).await.map_err(internal)? {
            return Err(coded("Reviewed person not found", PERSON_NOT_FOUND));
        }
        // each owner's faces are parked on a new person of their own.
        let mut p = Params::default();
        let (ids, group) = (p.uuids(&unknown), p.push(&person));
        let faces = db::rows(
            state,
            &format!(r#"select "asset_face"."id", "asset_face"."ownerId" from "asset_face" where "asset_face"."id" = any({ids}) and "asset_face"."personGroupId" = {group}::uuid"#),
            p.0,
        )
        .await
        .map_err(internal)?;
        let owner_of: HashMap<&str, &str> =
            faces.iter().filter_map(|f| Some((f["id"].as_str()?, f["ownerId"].as_str()?))).collect();
        let mut clusters: IndexMap<String, String> = IndexMap::new();
        for owner in unknown.iter().filter_map(|face| owner_of.get(face.as_str())) {
            if !clusters.contains_key(*owner) {
                let cluster = create_person(state, owner, None).await.map_err(internal)?;
                clusters.insert((*owner).to_owned(), cluster);
            }
        }
        parked_skipped += unknown.iter().filter(|face| !owner_of.contains_key(face.as_str())).count();
        let plan = Plan::repair(
            unknown
                .iter()
                .filter_map(|face| {
                    let cluster = clusters.get(*owner_of.get(face.as_str())?)?;
                    Some(Flagged { face: face.clone(), current: person.clone(), owner: cluster.clone(), lock: None })
                })
                .collect(),
        );
        let executed = execute(state, &plan).await;
        for cluster in clusters.values() {
            if count_all_faces(state, cluster).await.map_err(internal)? == 0 {
                delete_person(state, cluster).await.map_err(internal)?;
            }
        }
        let result = executed.map_err(internal)?;
        parked = result.moved;
        parked_skipped += result.skipped;
    }

    if count_eligible(state, None, Some(&person)).await.map_err(internal)? == 0
        && count_all_faces(state, &person).await.map_err(internal)? == 0
    {
        delete_unnamed(state, &person).await.map_err(internal)?;
    }

    let settled_ids: HashSet<&String> =
        move_faces.iter().chain(&stay).chain(&lock).chain(&detach).chain(&unknown).collect();
    if input.entire_cluster.is_some() || resolvable.iter().all(|id| settled_ids.contains(id)) {
        remove_from_latest(state, std::slice::from_ref(&person)).await.map_err(internal)?;
    }

    Ok(json!({
        "moved": result.moved,
        "declined": declined,
        "locked": locked,
        "detached": detached.len(),
        "unknown": parked,
        "skipped": result.skipped + pre_skipped + parked_skipped}))
}

/// the face and its photo for the admin face routes, tombstoned faces included for thumbnails.
async fn admin_face(state: &AppState, face: Uuid, live: bool) -> ApiResult<(Value, String)> {
    let live = if live { r#" and "asset"."deletedAt" is null"# } else { "" };
    let rows = db::rows(
        state,
        &format!(r#"select "asset_face".* from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" where "asset_face"."id" = $1::uuid{live} and "asset"."visibility" in ('archive', 'timeline')"#),
        vec![face.to_string()],
    )
    .await
    .map_err(internal)?;
    let row = rows.into_iter().next().ok_or_else(ApiError::not_found)?;
    let asset: Uuid = row["assetId"].as_str().and_then(|a| a.parse().ok()).ok_or_else(ApiError::not_found)?;
    let mut db = state.db();
    // `getFaceThumbnailSource`: the preview, else the thumbnail.
    let mut source = imora_core::db::assets::find_thumbnail(&mut db, asset, "preview", false).await?.path;
    if source.is_none() {
        source = imora_core::db::assets::find_thumbnail(&mut db, asset, "thumbnail", false).await?.path;
    }
    Ok((row, source.ok_or_else(ApiError::not_found)?))
}

/// `getAdminFaceThumbnail`: the face cropped out, made on request.
pub async fn face_thumbnail(state: &AppState, face: Uuid) -> ApiResult<axum::response::Response> {
    use axum::{body::Body, http::header, response::IntoResponse};
    let (row, source) = admin_face(state, face, false).await?;
    let config = db::config(state).await.map_err(internal)?;
    let quality = config["image"]["thumbnail"]["quality"].as_i64().unwrap_or(80) as i32;
    let colorspace = config["image"]["colorspace"].as_str().unwrap_or("p3").to_owned();
    let n = |key: &str| row[key].as_f64().unwrap_or(0.0);
    let bounds = (
        n("imageWidth"),
        n("imageHeight"),
        n("boundingBoxX1"),
        n("boundingBoxY1"),
        n("boundingBoxX2"),
        n("boundingBoxY2"),
    );
    let jpeg = tokio::task::spawn_blocking(move || {
        crate::thumbnail::render(std::path::Path::new(&source), bounds, quality, &colorspace)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    let body = Body::from_stream(futures_util::stream::once(async move { Ok::<_, std::io::Error>(jpeg) }));
    Ok((
        [(header::CACHE_CONTROL, imora_core::http::files::PRIVATE_WITH_CACHE), (header::CONTENT_TYPE, "image/jpeg")],
        body,
    )
        .into_response())
}

/// `getAdminFacePreview`: the photo the face is in.
pub async fn face_preview(
    state: &AppState,
    face: Uuid,
    request: axum::extract::Request,
) -> ApiResult<axum::response::Response> {
    let (_, source) = admin_face(state, face, true).await?;
    let options = imora_core::http::files::SendFile {
        content_type: Some(imora_media::lookup(&source)),
        cache_control: imora_core::http::files::PRIVATE_WITH_CACHE,
        file_name: None,
        disposition: "inline",
    };
    imora_core::http::files::send_file(std::path::Path::new(&source), request, options).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tallies_like_gallery() {
        let n = |p: &str, d: f64| (Some(p.to_string()), d);
        let tally = tally("a", &[n("b", 0.2), n("c", 0.1), n("b", 0.3), n("a", 0.25), n("c", 0.4), (None, 0.05)]);
        // b and c both have two votes, c is nearer.
        assert_eq!(tally.top_other.as_deref(), Some("c"));
        assert_eq!((tally.own_count, tally.top_other_count), (1, 2));
        let flag = FlagParams { min_faces: 2, vote_margin: 2, max_attribution_distance: 0.35 };
        assert_eq!(decide(&tally, flag).as_deref(), Some("c"));
        let tied = self::tally("a", &[n("c", 0.1), n("b", 0.1)]);
        assert_eq!(tied.top_other.as_deref(), Some("b"));
    }
}
