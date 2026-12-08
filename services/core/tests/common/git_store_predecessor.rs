//! Reconstruct only an empty synthetic Core92 fixture from the current installer.
//! The exact old catalog and component hashes must match before an upgrade test.
use lmm_core::core_schema;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
#[path = "git_store_sales_credit_predecessor.rs"]
mod sales_credit;
pub const PRE_MANIFEST: &str = "9c810c638b6a43cd03b439d5e93b2f4406723c7c41c5b0d734a3b8b410ea774c";
pub const PRE_CATALOG: &str = "e81f7782d46c47ea759d53fbc9aa9035ed4bbcd059451a1916b04adfe98c4162";
pub fn hex(value: impl AsRef<[u8]>) -> String {
    value
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
pub async fn catalog(connection: &mut PgConnection) -> Vec<u8> {
    let definitions: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(
        core_schema::schema_manifest().catalog.query_utf8,
    ))
    .fetch_all(connection)
    .await
    .unwrap();
    let mut digest = Sha256::new();
    for definition in definitions {
        digest.update((definition.len() as u64).to_be_bytes());
        digest.update(definition.as_bytes());
    }
    digest.finalize().to_vec()
}
pub async fn restore_core92(connection: &mut PgConnection) {
    sales_credit::restore_core93(connection).await;
    let empty: bool=sqlx::query_scalar(
        "SELECT NOT EXISTS(SELECT FROM core_gitstore.quotes) AND NOT EXISTS(SELECT FROM core_gitstore.orders)
         AND NOT EXISTS(SELECT FROM core_gitstore.rejections) AND NOT EXISTS(SELECT FROM core_gitstore.merchant_versions)
         AND NOT EXISTS(SELECT FROM core_gitstore.merchant_heads) AND NOT EXISTS(SELECT FROM core_gitstore.payment_bases)
         AND NOT EXISTS(SELECT FROM core_meta.git_store_upgrades)")
        .fetch_one(&mut *connection).await.unwrap();
    assert!(
        empty,
        "the synthetic predecessor cannot discard Git store business facts"
    );
    let source = include_str!("../../schema/commerce_self_purchase.sql");
    let function = source
        .split_once("CREATE OR REPLACE FUNCTION core_billing.post_ledger")
        .unwrap()
        .1
        .split_once("-- Owner-only receipt")
        .unwrap()
        .0;
    // Restore exactly the published old function body; never edit its migration.
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE OR REPLACE FUNCTION core_billing.post_ledger{function}"
    )))
    .execute(&mut *connection)
    .await
    .unwrap();
    sqlx::raw_sql(
        "DROP SCHEMA core_gitstore CASCADE; DROP TABLE core_meta.git_store_upgrades;
        DELETE FROM core_meta.component_contract WHERE name='git-store';",
    )
    .execute(&mut *connection)
    .await
    .unwrap();
    let mut prefix = core_schema::schema_manifest();
    prefix.components.truncate(92);
    let mut bytes = serde_json::to_vec(&prefix).unwrap();
    bytes.push(b'\n');
    assert_eq!(hex(Sha256::digest(bytes)), PRE_MANIFEST);
    let installed: std::collections::BTreeMap<String, String> =
        sqlx::query_as("SELECT name,encode(fingerprint,'hex') FROM core_meta.component_contract")
            .fetch_all(&mut *connection)
            .await
            .unwrap()
            .into_iter()
            .collect();
    let expected: std::collections::BTreeMap<String, String> = prefix
        .components
        .into_iter()
        .map(|component| (component.name.to_owned(), component.raw_schema_sha256))
        .collect();
    assert_eq!(installed, expected);
    let observed = catalog(connection).await;
    assert_eq!(hex(&observed), PRE_CATALOG);
    sqlx::query("UPDATE core_meta.runtime_contract SET catalog_fingerprint=$1 WHERE singleton")
        .bind(observed)
        .execute(connection)
        .await
        .unwrap();
}
