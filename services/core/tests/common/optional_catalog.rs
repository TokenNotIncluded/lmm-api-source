// Read-only failure evidence for exact optional-schema fixtures. The parent
// imports its own Core schema module so unit and integration tests use the same
// production check and catalog query. This never accepts or rewrites a receipt.
use super::core_schema;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::collections::BTreeMap;

pub async fn assert_ready(pool: &PgPool, fixture: &str, optional_sql: &[(&str, &[u8])]) {
    if let Err(error) = core_schema::managed_applications_ready(pool).await {
        let manifest = core_schema::schema_manifest();
        let mut manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        manifest_bytes.push(b'\n');
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await
            .unwrap();
        let definitions: Vec<String> =
            sqlx::query_scalar(sqlx::AssertSqlSafe(manifest.catalog.query_utf8))
                .fetch_all(&mut *tx)
                .await
                .unwrap();
        let mut catalog = Sha256::new();
        for definition in &definitions {
            catalog.update((definition.len() as u64).to_be_bytes());
            catalog.update(definition.as_bytes());
        }
        let (server_version_num, base_catalog, oauth_catalog): (i32, String, String) =
            sqlx::query_as(
                "SELECT current_setting('server_version_num')::integer,
                    (SELECT encode(catalog_fingerprint,'hex') FROM core_meta.runtime_contract WHERE singleton),
                    (SELECT encode(catalog_fingerprint,'hex') FROM core_oauth.contract WHERE singleton)",
            )
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        let installed: BTreeMap<String, String> = sqlx::query_as(
            "SELECT name,encode(fingerprint,'hex') FROM core_meta.component_contract",
        )
        .fetch_all(&mut *tx)
        .await
        .unwrap()
        .into_iter()
        .collect();
        tx.commit().await.unwrap();
        let expected: BTreeMap<String, String> = manifest
            .components
            .iter()
            .map(|component| {
                (
                    component.name.to_owned(),
                    component.raw_schema_sha256.clone(),
                )
            })
            .collect();
        let hex = |bytes: &[u8]| {
            let mut encoded = [0_u8; 64];
            zhex::encode_lower(bytes, &mut encoded).unwrap();
            std::str::from_utf8(&encoded).unwrap().to_owned()
        };
        let optional_sql_sha256: BTreeMap<String, String> = optional_sql
            .iter()
            .map(|(name, bytes)| (name.to_string(), hex(Sha256::digest(*bytes).as_ref())))
            .collect();
        let evidence = serde_json::json!({
            "fixture": fixture,
            "server_version_num": server_version_num,
            "component_count": manifest.components.len(),
            "component_receipts_match_manifest": installed == expected,
            "manifest_sha256": hex(Sha256::digest(manifest_bytes).as_ref()),
            "catalog_query_sha256": manifest.catalog.query_sha256,
            "base_catalog_sha256": base_catalog,
            "catalog_sha256": hex(catalog.finalize().as_ref()),
            "oauth_catalog_sha256": oauth_catalog,
            "optional_sql_sha256": optional_sql_sha256,
        });
        panic!("managed application catalog rejected: {error:?}; fixture evidence: {evidence}");
    }
}
