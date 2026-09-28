//! hand written sql for the queries gallery builds with kysely, which toasty's
//! query builder cannot express. every parameter is bound as text and cast in sql.

use toasty::stmt::Value;
use uuid::Uuid;

use crate::error::ApiResult;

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

    async fn try_rows(self, db: &mut dyn toasty::Executor) -> Result<Vec<Vec<Value>>, toasty::Error> {
        let mut query = toasty::sql::query(self.text);
        for param in self.params {
            query = query.bind(param);
        }
        Ok(query
            .exec(db)
            .await?
            .into_iter()
            .map(|row| match row {
                Value::Record(record) => record.fields.to_vec(),
                value => vec![value],
            })
            .collect())
    }

    async fn rows(self, db: &mut dyn toasty::Executor) -> ApiResult<Vec<Vec<Value>>> {
        Ok(self.try_rows(db).await?)
    }

    /// runs the statement and returns how many rows it returned.
    pub async fn execute(self, db: &mut dyn toasty::Executor) -> ApiResult<usize> {
        Ok(self.rows(db).await?.len())
    }

    /// runs the statement, handing database errors back as text, to tell constraint violations apart.
    pub async fn try_execute(self, db: &mut dyn toasty::Executor) -> Result<usize, String> {
        self.try_rows(db).await.map(|rows| rows.len()).map_err(|error| format!("{error:?}"))
    }

    /// the first column of the first row, as text.
    pub async fn text(self, db: &mut dyn toasty::Executor) -> ApiResult<Option<String>> {
        Ok(self.rows(db).await?.into_iter().next().and_then(|row| match row.into_iter().next() {
            Some(Value::String(text)) => Some(text),
            _ => None,
        }))
    }

    /// the first column of every row, as uuids.
    pub async fn uuids_column(self, db: &mut dyn toasty::Executor) -> ApiResult<Vec<Uuid>> {
        Ok(self
            .rows(db)
            .await?
            .into_iter()
            .filter_map(|row| match row.into_iter().next() {
                Some(Value::Uuid(id)) => Some(id),
                _ => None,
            })
            .collect())
    }

    /// every row, as the text of each column.
    pub async fn text_rows(self, db: &mut dyn toasty::Executor) -> ApiResult<Vec<Vec<Option<String>>>> {
        self.try_text_rows(db).await.map_err(crate::error::ApiError::internal)
    }

    /// [`Sql::text_rows`], handing database errors back as text.
    pub async fn try_text_rows(self, db: &mut dyn toasty::Executor) -> Result<Vec<Vec<Option<String>>>, String> {
        Ok(self
            .try_rows(db)
            .await
            .map_err(|error| format!("{error:?}"))?
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|value| match value {
                        Value::String(text) => Some(text),
                        Value::Uuid(id) => Some(id.to_string()),
                        Value::Bool(b) => Some(b.to_string()),
                        Value::Null => None,
                        other => Some(format!("{other:?}")),
                    })
                    .collect()
            })
            .collect())
    }
}
