/// imora's startup schema work alone, on the database at `IMORA_MIGRATE_URL`.
#[tokio::test]
#[ignore = "needs a database in IMORA_MIGRATE_URL"]
async fn migrate() {
    let url = std::env::var("IMORA_MIGRATE_URL").expect("IMORA_MIGRATE_URL");
    imora_core::db::bootstrap::bootstrap(&url).await.unwrap();
}
