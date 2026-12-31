mod catalog;
use anyhow::Result;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

#[tokio::main]
async fn main() -> Result<()> {
    let options = PgConnectOptions::new()
        .host("localhost")
        .username("dbo")
        .database("airstrike");
    let pool = PgPoolOptions::new()
        .max_connections(6)
        .connect_with(options)
        .await?;
    sqlx::migrate!("backend/db/migrations").run(&pool).await?;
    Ok(())
}
