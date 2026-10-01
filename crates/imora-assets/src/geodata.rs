//! gallery's reverse geocoding data, `MapRepository.init`: the geonames places with population
//! 500 or more and the natural earth country borders, imported from `IMORA_GEODATA` when the
//! folder's date differs from the `reverse-geocoding-state` of the last import.
//! unlike gallery, a missing file leaves the tables as they are, and the import runs in one
//! transaction, so a failure never leaves them half filled.

use std::{collections::HashMap, path::Path};

use serde_json::{Value, json};
use tokio::io::AsyncBufReadExt;

use imora_core::{
    db::{ExecutorExt, Tx},
    state::AppState,
};
use imora_js as js;

/// `DatabaseLock.GeodataImport`.
const GEODATA_LOCK: i64 = 100;
/// `citiesFile`.
const CITIES_FILE: &str = "cities500.txt";
const DATE_FILE: &str = "geodata-date.txt";
const ADMIN1_FILE: &str = "admin1CodesASCII.txt";
const ADMIN2_FILE: &str = "admin2Codes.txt";
const COUNTRIES_FILE: &str = "ne_10m_admin_0_countries.geojson";
/// rows per insert, like gallery's batches.
const BATCH: usize = 5000;

/// `MetadataService.init`: imports the geodata with the metadata extraction queue paused, so no
/// asset is geocoded against half the places. a failure leaves the previous places and is logged,
/// where gallery would stop.
pub async fn init(state: &AppState) -> anyhow::Result<()> {
    tracing::info!("Initializing metadata service");
    let queue = state.jobs.queue_handle("metadataExtraction").await?;
    queue.set_paused(true).await?;
    let result = import(&mut state.db(), &state.config.geodata).await;
    queue.set_paused(false).await?;
    match result {
        Ok(()) => tracing::info!("Initialized local reverse geocoder"),
        Err(error) => tracing::error!("Unable to initialize reverse geocoding: {error:#}"),
    }
    Ok(())
}

/// imports the files in `folder` unless the last import came from the same ones.
pub async fn import(db: &mut imora_core::db::Db, folder: &Path) -> anyhow::Result<()> {
    let missing: Vec<_> = [DATE_FILE, ADMIN1_FILE, ADMIN2_FILE, CITIES_FILE, COUNTRIES_FILE]
        .into_iter()
        .filter(|file| !folder.join(file).is_file())
        .collect();
    if !missing.is_empty() {
        tracing::warn!(
            "geodata files missing from {} ({}), reverse geocoding keeps the places already imported",
            folder.display(),
            missing.join(", ")
        );
        return Ok(());
    }
    let date = tokio::fs::read_to_string(folder.join(DATE_FILE)).await?;

    let mut tx = db.transaction().await?;
    tx.run("select pg_advisory_xact_lock($1)", &[&GEODATA_LOCK]).await?;
    let state = imora_core::db::system_metadata(&mut tx, "reverse-geocoding-state").await?;
    if state.as_ref().and_then(|s| s.get("lastUpdate")).and_then(Value::as_str) == Some(date.as_str()) {
        return Ok(());
    }

    tracing::info!("Importing geodata from {}", folder.display());
    import_geodata(&mut tx, folder).await?;
    import_natural_earth_countries(&mut tx, folder).await?;
    let state = json!({ "lastUpdate": date, "lastImportFileName": CITIES_FILE }).to_string();
    tx.run(
        r#"insert into "system_metadata" ("key", "value") values ('reverse-geocoding-state', $1::text::jsonb)
        on conflict ("key") do update set "value" = $1::text::jsonb"#,
        &[&state],
    )
    .await?;
    tx.commit().await?;
    tracing::info!("Geodata import completed");
    Ok(())
}

/// `importGeodata`: a fresh `geodata_places` filled from cities500, then its indexes.
async fn import_geodata(tx: &mut Tx, folder: &Path) -> anyhow::Result<()> {
    let admin1 = load_admin(&folder.join(ADMIN1_FILE)).await?;
    let admin2 = load_admin(&folder.join(ADMIN2_FILE)).await?;

    tx.run(r#"drop table if exists "geodata_places_tmp""#, &[]).await?;
    tx.run("CREATE TABLE geodata_places_tmp (LIKE geodata_places INCLUDING ALL EXCLUDING INDEXES)", &[]).await?;
    tx.run(r#"drop table "geodata_places""#, &[]).await?;
    tx.run(r#"alter table "geodata_places_tmp" rename to "geodata_places""#, &[]).await?;
    tx.run(
        r#"create index "IDX_geodata_gist_earthcoord" on "geodata_places" using gist (ll_to_earth_public(latitude, longitude))"#,
        &[],
    )
    .await?;

    let start = std::time::Instant::now();
    let file = tokio::fs::File::open(folder.join(CITIES_FILE)).await?;
    let mut lines = tokio::io::BufReader::new(file).lines();
    let mut places = Places::default();
    let mut count = 0;
    while let Some(line) = lines.next_line().await? {
        let fields: Vec<&str> = line.split('\t').collect();
        if (fields.get(7) == Some(&"PPLX") && fields.get(8) != Some(&"AU")) || fields.get(7) == Some(&"PPLH") {
            continue;
        }
        places.push(&fields, &admin1, &admin2)?;
        if places.ids.len() >= BATCH {
            count += places.insert(tx).await?;
        }
    }
    count += places.insert(tx).await?;
    let seconds = start.elapsed().as_secs_f64();
    tracing::info!(
        "Successfully imported {count} geodata records in {seconds:.2}s ({} records/second)",
        (count as f64 / seconds).round()
    );

    // `createGeodataIndices`.
    tx.run("ALTER TABLE geodata_places ADD PRIMARY KEY (id) WITH (FILLFACTOR = 100)", &[]).await?;
    for (index, column) in [
        ("idx_geodata_places_alternate_names", r#""alternateNames""#),
        ("idx_geodata_places_name", "name"),
        ("idx_geodata_places_admin1_name", r#""admin1Name""#),
        ("idx_geodata_places_admin2_name", r#""admin2Name""#),
    ] {
        let sql =
            format!(r#"create index "{index}" on "geodata_places" using gin (f_unaccent({column}) gin_trgm_ops)"#);
        tx.run(&sql, &[]).await?;
    }
    Ok(())
}

/// `loadAdmin`: the code in the first column to the name in the second, the last line winning.
async fn load_admin(path: &Path) -> anyhow::Result<HashMap<String, Option<String>>> {
    let text = tokio::fs::read_to_string(path).await?;
    Ok(parse_admin(&text))
}

fn parse_admin(text: &str) -> HashMap<String, Option<String>> {
    text.lines()
        .map(|line| {
            let mut fields = line.split('\t');
            (fields.next().unwrap_or_default().to_string(), fields.next().map(str::to_string))
        })
        .collect()
}

/// a batch of `geodata_places` rows, column by column for `unnest`.
#[derive(Default)]
struct Places {
    ids: Vec<i32>,
    names: Vec<Option<String>>,
    alternate_names: Vec<Option<String>>,
    latitudes: Vec<f64>,
    longitudes: Vec<f64>,
    country_codes: Vec<Option<String>>,
    admin1_codes: Vec<Option<String>>,
    admin2_codes: Vec<Option<String>>,
    modification_dates: Vec<Option<String>>,
    admin1_names: Vec<Option<String>>,
    admin2_names: Vec<Option<String>>,
}

impl Places {
    /// one line of cities500, read like `loadCities500`.
    fn push(
        &mut self,
        fields: &[&str],
        admin1: &HashMap<String, Option<String>>,
        admin2: &HashMap<String, Option<String>>,
    ) -> anyhow::Result<()> {
        let field = |i: usize| fields.get(i).map(|f| (*f).to_string());
        let text = |i: usize| fields.get(i).copied().unwrap_or("undefined");
        let id = parse_int(text(0)).ok_or_else(|| anyhow::anyhow!("invalid geodata id {:?}", text(0)))?;
        self.ids.push(id);
        self.names.push(field(1));
        self.alternate_names.push(field(3));
        self.latitudes.push(fields.get(4).map_or(f64::NAN, |f| js::parse_number(f)));
        self.longitudes.push(fields.get(5).map_or(f64::NAN, |f| js::parse_number(f)));
        self.country_codes.push(field(8));
        self.admin1_codes.push(field(10));
        self.admin2_codes.push(field(11));
        self.modification_dates.push(field(18));
        self.admin1_names.push(admin1.get(&format!("{}.{}", text(8), text(10))).cloned().flatten());
        self.admin2_names.push(admin2.get(&format!("{}.{}.{}", text(8), text(10), text(11))).cloned().flatten());
        Ok(())
    }

    async fn insert(&mut self, tx: &mut Tx) -> anyhow::Result<usize> {
        let count = self.ids.len();
        if count == 0 {
            return Ok(0);
        }
        tx.run(
            r#"insert into "geodata_places" ("id", "name", "alternateNames", "latitude", "longitude", "countryCode",
                "admin1Code", "admin2Code", "modificationDate", "admin1Name", "admin2Name")
            select * from unnest($1::int4[], $2::text[], $3::text[], $4::float8[], $5::float8[], $6::text[],
                $7::text[], $8::text[], $9::text[]::date[], $10::text[], $11::text[])"#,
            &[
                &self.ids,
                &self.names,
                &self.alternate_names,
                &self.latitudes,
                &self.longitudes,
                &self.country_codes,
                &self.admin1_codes,
                &self.admin2_codes,
                &self.modification_dates,
                &self.admin1_names,
                &self.admin2_names,
            ],
        )
        .await?;
        *self = Self::default();
        Ok(count)
    }
}

/// `Number.parseInt`: leading whitespace, a sign and the digits that follow.
fn parse_int(text: &str) -> Option<i32> {
    let text = js::trim_start(text);
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-') => (-1, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => (1, text),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    digits[..end].parse::<i32>().ok().map(|n| sign * n)
}

/// `importNaturalEarthCountries`: a fresh `naturalearth_countries` with the outer ring of each
/// polygon of each country.
async fn import_natural_earth_countries(tx: &mut Tx, folder: &Path) -> anyhow::Result<()> {
    let text = tokio::fs::read_to_string(folder.join(COUNTRIES_FILE)).await?;
    let Some(countries) = parse_countries(&serde_json::from_str(&text)?) else {
        tracing::error!("Invalid GeoJSON FeatureCollection");
        return Ok(());
    };

    tx.run(
        "CREATE TABLE naturalearth_countries_tmp (LIKE naturalearth_countries INCLUDING ALL EXCLUDING INDEXES)",
        &[],
    )
    .await?;
    tx.run(r#"drop table "naturalearth_countries""#, &[]).await?;
    tx.run(r#"alter table "naturalearth_countries_tmp" rename to "naturalearth_countries""#, &[]).await?;
    // one statement, so the ids follow the file's order.
    let column = |i: usize| countries.iter().map(|c| c[i].clone()).collect::<Vec<Option<String>>>();
    tx.run(
        r#"insert into "naturalearth_countries" ("admin", "admin_a3", "type", "coordinates")
        select "admin", "admin_a3", "type", "coordinates"::polygon
        from unnest($1::text[], $2::text[], $3::text[], $4::text[]) with ordinality as t("admin", "admin_a3", "type", "coordinates", "n")
        order by "n""#,
        &[&column(0), &column(1), &column(2), &column(3)],
    )
    .await?;
    tx.run("ALTER TABLE naturalearth_countries ADD PRIMARY KEY (id) WITH (FILLFACTOR = 100)", &[]).await?;
    Ok(())
}

/// the rows of a geojson feature collection: admin, admin_a3, type and the polygon as text, or
/// `None` when it is no feature collection.
fn parse_countries(json: &Value) -> Option<Vec<[Option<String>; 4]>> {
    if json["type"] != "FeatureCollection" {
        return None;
    }
    let features = json["features"].as_array()?;
    let mut rows = Vec::new();
    for feature in features {
        let geometry = &feature["geometry"];
        let polygon = geometry["type"] == "Polygon";
        for entry in geometry["coordinates"].as_array().into_iter().flatten() {
            let ring = if geometry["type"] == "MultiPolygon" { &entry[0] } else { entry };
            let points: Vec<String> = ring
                .as_array()
                .into_iter()
                .flatten()
                .map(|point| format!("({},{})", js::to_string(&point[0]), js::to_string(&point[1])))
                .collect();
            let property = |key: &str| feature["properties"][key].as_str().map(str::to_string);
            rows.push([
                property("ADMIN"),
                property("ADM0_A3"),
                property("TYPE"),
                Some(format!("({})", points.join(", "))),
            ]);
            if polygon {
                break;
            }
        }
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_codes() {
        let admin = parse_admin("FR.11\tÎle-de-France\tIle-de-France\t3012874\nAD.02\nFR.11\tParis region");
        assert_eq!(admin["FR.11"].as_deref(), Some("Paris region"));
        assert_eq!(admin["AD.02"], None);
    }

    #[test]
    fn places() {
        let line = "2988507\tParis\tParis\tLutece,Paris\t48.85341\t2.3488\tP\tPPLC\tFR\t\t11\t75\t751\t75056\t2138551\t\t42\tEurope/Paris\t2024-06-10";
        let fields: Vec<&str> = line.split('\t').collect();
        let admin1 = parse_admin("FR.11\tÎle-de-France");
        let admin2 = parse_admin("FR.11.75\tParis");
        let mut places = Places::default();
        places.push(&fields, &admin1, &admin2).unwrap();
        assert_eq!(places.ids, [2_988_507]);
        assert_eq!(places.latitudes, [48.85341]);
        assert_eq!(places.alternate_names[0].as_deref(), Some("Lutece,Paris"));
        assert_eq!(places.modification_dates[0].as_deref(), Some("2024-06-10"));
        assert_eq!(places.admin1_names[0].as_deref(), Some("Île-de-France"));
        assert_eq!(places.admin2_names[0].as_deref(), Some("Paris"));
    }

    #[test]
    fn ints() {
        assert_eq!(parse_int("123"), Some(123));
        assert_eq!(parse_int("  42abc"), Some(42));
        assert_eq!(parse_int("-7"), Some(-7));
        assert_eq!(parse_int("x"), None);
    }

    #[test]
    fn countries() {
        let json = json!({ "type": "FeatureCollection", "features": [
            { "properties": { "ADMIN": "A", "ADM0_A3": "AAA", "TYPE": "Country" },
              "geometry": { "type": "Polygon", "coordinates": [[[1.5, 2], [3, 4e-7]], [[9, 9]]] } },
            { "properties": { "ADMIN": "B", "ADM0_A3": "BBB", "TYPE": "Sovereign country" },
              "geometry": { "type": "MultiPolygon", "coordinates": [[[[1, 1]], [[2, 2]]], [[[5, 6]]]] } },
        ]});
        let rows = parse_countries(&json).unwrap();
        let polygons: Vec<_> = rows.iter().map(|row| row[3].as_deref().unwrap()).collect();
        assert_eq!(polygons, ["((1.5,2), (3,4e-7))", "((1,1))", "((5,6))"]);
        assert_eq!(rows[1][1].as_deref(), Some("BBB"));
        assert!(parse_countries(&json!({ "type": "Feature" })).is_none());
    }
}
