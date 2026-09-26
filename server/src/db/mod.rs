pub mod models;

pub use models::*;

pub async fn connect(url: &str) -> toasty::Result<toasty::Db> {
    toasty::Db::builder().models(toasty::models!(crate::*)).connect(url).await
}
