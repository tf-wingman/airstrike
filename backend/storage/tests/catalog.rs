//! A release cannot advertise different extension ownership or templates in
//! Rust and PostgreSQL. Compare decoded values independently of JSON formatting.

use airstrike_storage::Store;
use serde_json::Value;
use sqlx::{Connection, PgConnection};

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Role {
    code: String,
    ownership: String,
    extension_role_id: Option<i16>,
    extension: Option<String>,
    template: Option<Value>,
}

#[tokio::test]
async fn catalog_ownership_and_templates_match_the_compiled_release() -> anyhow::Result<()> {
    let Ok(url) = std::env::var("AIRSTRIKE_TEST_DATABASE_URL") else {
        return Ok(());
    };
    Store::migrate(&std::env::var("AIRSTRIKE_TEST_MIGRATION_URL")?).await?;
    let mut connection = PgConnection::connect(&url).await?;
    let mut stored = sqlx::query_as::<_, Role>(
        "SELECT p.code, p.ownership, p.extension_role_id, e.code AS extension, p.template
         FROM catalog.program_role p
         LEFT JOIN catalog.extension_role e ON e.id = p.extension_role_id",
    )
    .fetch_all(&mut connection)
    .await?;
    let mut compiled = Vec::new();
    for role in airstrike_core::programs::catalog().roles {
        let extension_role_id = match role.kind.as_str() {
            "collector" => Some(1),
            "parser" => Some(2),
            "renderer" => Some(3),
            "recovery" => Some(4),
            _ => None,
        };
        compiled.push(Role {
            code: role.key,
            ownership: role.ownership,
            extension_role_id,
            extension: extension_role_id.map(|_| role.kind),
            template: extension_role_id
                .map(|_| serde_json::from_str(&role.content))
                .transpose()?,
        });
    }
    for roles in [&mut stored, &mut compiled] {
        roles.sort_unstable_by(|a, b| a.code.cmp(&b.code));
    }
    assert_eq!(stored, compiled);
    Ok(())
}
