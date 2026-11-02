//! face similarity search over the face embeddings, which recognition, suggestions and face repair share.

use imora_core::{db::raw::Sql, state::AppState};
use imora_js as js;

use serde_json::Value;

/// whose assets `searchFaces` looks through.
#[derive(Clone, Copy)]
pub enum FaceScope<'a> {
    Owner(&'a str),
    /// every member of the cluster group, as upstream's recognition pools them.
    Cluster(&'a str),
}

/// filters of `searchFaces` beyond the scope, the embedding and the distance.
#[derive(Default)]
pub struct FaceSearch<'a> {
    /// `Some(true)` only faces with a person, `Some(false)` only faces without.
    pub has_person: Option<bool>,
    pub min_birth_date: Option<&'a str>,
    pub visibility: Option<&'a [&'a str]>,
}

/// `searchRepository.searchFaces`, under the face index probes.
pub async fn search_faces(
    state: &AppState,
    scope: FaceScope<'_>,
    embedding: &str,
    max_distance: f64,
    results: i64,
    filters: FaceSearch<'_>,
) -> anyhow::Result<Vec<Value>> {
    if !(1..=1000).contains(&results) {
        anyhow::bail!("Invalid value for 'numResults': {results}");
    }
    let probes = imora_core::db::vector::index_probes(&mut state.db(), "face_index")
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mut db = state.db();
    let mut tx = db.transaction().await?;
    let mut set = Sql::default();
    set.push(&format!("set local vchordrq.probes = {probes}"));
    set.try_execute(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    let mut sql = Sql::default();
    let embedding = sql.param(embedding);
    let scope = match scope {
        FaceScope::Owner(owner) => format!(r#""asset"."ownerId" = any({}::uuid[])"#, sql.param(format!("{{{owner}}}"))),
        FaceScope::Cluster(cluster) => format!(
            r#""asset"."ownerId" in (select "user"."id" from "user" where "user"."clusterGroupId" = {}::uuid)"#,
            sql.param(cluster)
        ),
    };
    let visibility = match filters.visibility {
        Some(list) => {
            let values: Vec<String> = list.iter().map(|v| format!("{}::asset_visibility_enum", sql.param(v))).collect();
            format!(r#" and "asset"."visibility" in ({})"#, values.join(", "))
        }
        None => String::new(),
    };
    let person = match filters.has_person {
        Some(true) => r#" and "asset_face"."personGroupId" is not null"#,
        Some(false) => r#" and "asset_face"."personGroupId" is null"#,
        None => "",
    };
    let birth = match filters.min_birth_date {
        Some(date) => format!(
            r#" and not exists (select "person"."personGroupId" from "person" where "person"."personGroupId" = "asset_face"."personGroupId" and "person"."birthDate" > {}::timestamptz)"#,
            sql.param(date)
        ),
        None => String::new(),
    };
    let (limit, distance) = (sql.param(results), sql.param(js::number_to_string(max_distance)));
    sql.push(&format!(
        r#"select coalesce(json_agg(t), '[]')::text from (with "cte" as (select "asset_face"."id", "asset_face"."personGroupId", face_search.embedding <=> {embedding}::vector as "distance" from "asset_face" inner join "asset" on "asset"."id" = "asset_face"."assetId" inner join "face_search" on "face_search"."faceId" = "asset_face"."id" where {scope} and "asset"."deletedAt" is null{visibility} and "asset_face"."deletedAt" is null{person}{birth} order by "distance" limit {limit}::int8) select * from "cte" where "cte"."distance" <= {distance}::float8) t"#
    ));
    let rows = sql.try_text_rows(&mut tx).await.map_err(|e| anyhow::anyhow!(e))?;
    tx.commit().await?;
    let text = rows.into_iter().next().and_then(|r| r.into_iter().next()).flatten();
    Ok(serde_json::from_str(text.as_deref().unwrap_or("[]"))?)
}
