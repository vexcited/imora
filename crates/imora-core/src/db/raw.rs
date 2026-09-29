//! hand written sql for the queries gallery builds with kysely. every parameter goes in text format
//! with its type left for postgres to infer from the sql, like gallery's driver sends them, and
//! every result column is read back as text.

use std::error::Error as StdError;

use bytes::BytesMut;
use tokio_postgres::{
    Row,
    types::{Format, FromSql, IsNull, Kind, ToSql, Type, to_sql_checked},
};
use uuid::Uuid;

use super::pool::{DbError, Executor, Param};
use crate::error::{ApiError, ApiResult};

#[derive(Default)]
pub struct Sql {
    pub text: String,
    params: Vec<String>,
}

impl Sql {
    /// binds `value` and returns its placeholder.
    pub fn param(&mut self, value: impl ToString) -> String {
        self.params.push(value.to_string());
        format!("${}", self.params.len())
    }

    /// binds a uuid array, written as a postgres array literal.
    pub fn uuids(&mut self, ids: &[Uuid]) -> String {
        let literal = format!("{{{}}}", ids.iter().map(Uuid::to_string).collect::<Vec<_>>().join(","));
        format!("{}::uuid[]", self.param(literal))
    }

    pub fn push(&mut self, text: &str) -> &mut Self {
        self.text.push_str(text);
        self
    }

    /// a parameter written `$1::uuid[]` is left for postgres to type, and becomes a `uuid[]` parsed
    /// once when bound, where a `text` one is cast again for every row a scan looks at (`array_in` is
    /// only stable). the rest go as `text`, which never fails to prepare: a failed prepare would
    /// abort the transaction around it.
    async fn rows(self, db: &mut dyn Executor) -> Result<Vec<Row>, DbError> {
        let cast = cast_params(&self.text, self.params.len());
        let types: Vec<Type> = cast.iter().map(|cast| if *cast { Type::UNKNOWN } else { Type::TEXT }).collect();
        let params: Vec<TextParam<'_>> = self.params.iter().map(|p| TextParam(p)).collect();
        let params: Vec<Param<'_>> = params.iter().map(|p| p as Param<'_>).collect();
        db.query(&self.text, &types, &params).await
    }

    /// runs the statement and returns how many rows it returned.
    pub async fn execute(self, db: &mut dyn Executor) -> ApiResult<usize> {
        Ok(self.rows(db).await?.len())
    }

    /// runs the statement, handing database errors back as text, to tell constraint violations apart.
    pub async fn try_execute(self, db: &mut dyn Executor) -> Result<usize, String> {
        self.rows(db).await.map(|rows| rows.len()).map_err(|error| error.to_string())
    }

    /// the first column of the first row, when it is text.
    pub async fn text(self, db: &mut dyn Executor) -> ApiResult<Option<String>> {
        let rows = self.rows(db).await?;
        let Some(row) = rows.first() else { return Ok(None) };
        if row.columns().first().is_none_or(|column| !is_text(column.type_())) {
            return Ok(None);
        }
        Ok(cell(row, 0)?)
    }

    /// the first column of every row, as uuids.
    pub async fn uuids_column(self, db: &mut dyn Executor) -> ApiResult<Vec<Uuid>> {
        let rows = self.rows(db).await?;
        rows.iter()
            .filter(|row| row.columns().first().is_some_and(|c| *c.type_() == Type::UUID))
            .filter_map(|row| row.get::<_, Option<Uuid>>(0).map(Ok))
            .collect()
    }

    /// every row, as the text of each column.
    pub async fn text_rows(self, db: &mut dyn Executor) -> ApiResult<Vec<Vec<Option<String>>>> {
        self.try_text_rows(db).await.map_err(ApiError::internal)
    }

    /// the first column of every row, parsed as json.
    pub async fn json_rows(self, db: &mut dyn Executor) -> ApiResult<Vec<serde_json::Value>> {
        let rows = self.text_rows(db).await?;
        rows.into_iter()
            .filter_map(|row| row.into_iter().next().flatten())
            .map(|text| serde_json::from_str(&text).map_err(ApiError::internal))
            .collect()
    }

    /// the first column of the first row, parsed as json.
    pub async fn json_row(self, db: &mut dyn Executor) -> ApiResult<Option<serde_json::Value>> {
        Ok(self.json_rows(db).await?.into_iter().next())
    }

    /// [`Sql::text_rows`], handing database errors back as text.
    pub async fn try_text_rows(self, db: &mut dyn Executor) -> Result<Vec<Vec<Option<String>>>, String> {
        let rows = self.rows(db).await.map_err(|error| error.to_string())?;
        rows.iter()
            .map(|row| (0..row.len()).map(|index| cell(row, index)).collect::<Result<Vec<_>, _>>())
            .collect::<Result<_, _>>()
            .map_err(|error| error.to_string())
    }
}

fn is_text(ty: &Type) -> bool {
    matches!(*ty, Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN | Type::JSON | Type::JSONB)
        || matches!(ty.kind(), Kind::Enum(_))
}

/// a column read back as text: text, enums and json as they are, uuids hyphenated, booleans and
/// integers as their literals. the queries cast anything else to text in sql.
/// which of the `count` parameters `$1`, `$2`, ... postgres may type on its own: those the sql only
/// uses as `$n::type`. the others, unused or used bare, go as `text`, as they always could.
fn cast_params(sql: &str, count: usize) -> Vec<bool> {
    // none: not seen yet, some(true): only ever cast, some(false): used bare at least once.
    let mut seen: Vec<Option<bool>> = vec![None; count];
    let bytes = sql.as_bytes();
    let mut index = 0;
    while let Some(offset) = memchr::memchr(b'$', &bytes[index..]) {
        index += offset + 1;
        let digits = bytes[index..].iter().take_while(|b| b.is_ascii_digit()).count();
        let cast = bytes[index + digits..].starts_with(b"::");
        if let Ok(n) = sql[index..index + digits].parse::<usize>()
            && let Some(slot) = n.checked_sub(1).and_then(|i| seen.get_mut(i))
        {
            *slot = Some(slot.unwrap_or(true) && cast);
        }
        index += digits;
    }
    seen.into_iter().map(|seen| seen == Some(true)).collect()
}

/// a parameter in postgres' text format, which every type reads.
#[derive(Debug)]
struct TextParam<'a>(&'a str);

impl ToSql for TextParam<'_> {
    fn to_sql(&self, _: &Type, out: &mut BytesMut) -> Result<IsNull, Box<dyn StdError + Sync + Send>> {
        out.extend_from_slice(self.0.as_bytes());
        Ok(IsNull::No)
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    fn encode_format(&self, _: &Type) -> Format {
        Format::Text
    }

    to_sql_checked!();
}

struct Text(String);

impl<'a> FromSql<'a> for Text {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn StdError + Sync + Send>> {
        Ok(Text(match *ty {
            Type::UUID => Uuid::from_slice(raw)?.to_string(),
            Type::BOOL => bool::from_sql(ty, raw)?.to_string(),
            Type::INT2 => i16::from_sql(ty, raw)?.to_string(),
            Type::INT4 => i32::from_sql(ty, raw)?.to_string(),
            Type::INT8 => i64::from_sql(ty, raw)?.to_string(),
            // binary jsonb is a version byte, then the text.
            Type::JSONB => std::str::from_utf8(raw.get(1..).unwrap_or_default())?.to_owned(),
            _ => std::str::from_utf8(raw)?.to_owned(),
        }))
    }

    fn accepts(ty: &Type) -> bool {
        is_text(ty) || matches!(*ty, Type::UUID | Type::BOOL | Type::INT2 | Type::INT4 | Type::INT8)
    }
}

fn cell(row: &Row, index: usize) -> Result<Option<String>, tokio_postgres::Error> {
    Ok(row.try_get::<_, Option<Text>>(index)?.map(|Text(text)| text))
}

/// a timestamp column formatted in sql like javascript's `Date.prototype.toISOString`.
pub fn iso_sql(expression: &str) -> String {
    format!(r#"to_char(({expression}) at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')"#)
}

#[cfg(test)]
mod tests {
    use super::cast_params;

    #[test]
    fn only_parameters_always_cast_are_left_to_postgres() {
        let cast = cast_params("select $1::uuid, $2, $3::uuid[], $4::int, $4 where x = $10::text", 10);
        assert_eq!(cast, [true, false, true, false, false, false, false, false, false, true]);
        assert_eq!(cast_params("select '$' || 1", 1), [false]);
        assert_eq!(cast_params("select $2::uuid", 1), [false]);
    }
}
