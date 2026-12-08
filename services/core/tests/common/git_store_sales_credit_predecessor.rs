//! Empty disposable Core94 fixture -> exact published Core93 catalog.
//! Never used by production or an existing-data migration.
use super::{catalog, hex};
use lmm_core::core_schema;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;

const PRE_MANIFEST: &str = "6b28c1ef48fb1feb359f297ac2c0bc3573cd56627c5579e55a1175fb4331d84d";
const PRE_CATALOG: &str = "9fd87356a436b42b0c04840d2be468c1d4b6db3a176bc0ce65c432b9b91f97e7";

fn original_function(source: &str, marker: &str, name: &str) -> String {
    let definition = source
        .split_once(marker)
        .unwrap()
        .1
        .split_once("END $$;")
        .unwrap()
        .0;
    format!("CREATE OR REPLACE FUNCTION {name}{definition}END $$;")
}

pub async fn restore_core93(connection: &mut PgConnection) {
    assert_eq!(core_schema::component_count(), 94);
    let empty: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS(SELECT FROM core_billing.ledger_journals)
         AND NOT EXISTS(SELECT FROM core_billing.ledger_entries)
         AND NOT EXISTS(SELECT FROM core_billing.ledger_operations)
         AND NOT EXISTS(SELECT FROM core_billing.ledger_accounts WHERE owner_account_id IS NOT NULL)
         AND NOT EXISTS(SELECT FROM core_meta.git_store_sales_credit_upgrades)",
    )
    .fetch_one(&mut *connection)
    .await
    .unwrap();
    assert!(
        empty,
        "the synthetic predecessor cannot discard financial facts"
    );
    for ddl in [
        original_function(
            include_str!("../../schema/git_store.sql"),
            "CREATE OR REPLACE FUNCTION core_billing.post_ledger",
            "core_billing.post_ledger",
        ),
        original_function(
            include_str!("../../schema/ledger.sql"),
            "CREATE FUNCTION core_billing.open_ledger_wallet",
            "core_billing.open_ledger_wallet",
        ),
        original_function(
            include_str!("../../schema/referral_ledger_revision.sql"),
            "CREATE OR REPLACE FUNCTION core_billing.ledger_apply_entry",
            "core_billing.ledger_apply_entry",
        ),
        original_function(
            include_str!("../../schema/commerce_partial_refunds.sql"),
            "CREATE FUNCTION core_commerce.post_refund_delta",
            "core_commerce.post_refund_delta",
        ),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(ddl))
            .execute(&mut *connection)
            .await
            .unwrap();
    }
    sqlx::raw_sql(
        "DROP FUNCTION IF EXISTS core_billing.git_store_sales_credit_route(jsonb,bigint,jsonb);
         DROP TABLE core_meta.git_store_sales_credit_upgrades;
         ALTER TABLE core_billing.ledger_accounts DROP CONSTRAINT ledger_accounts_bucket_check;
         ALTER TABLE core_billing.ledger_accounts DROP CONSTRAINT ledger_accounts_check;
         ALTER TABLE core_billing.ledger_accounts ADD CONSTRAINT ledger_accounts_bucket_check
           CHECK(bucket IN ('wallet','reserved','debt','affiliate','clearing','revenue'));
         ALTER TABLE core_billing.ledger_accounts ADD CONSTRAINT ledger_accounts_check
           CHECK((owner_account_id IS NOT NULL)=(bucket IN ('wallet','reserved','debt','affiliate')));
         DELETE FROM core_meta.component_contract WHERE name='git-store-sales-credit';",
    )
    .execute(&mut *connection)
    .await
    .unwrap();
    let mut prefix = core_schema::schema_manifest();
    prefix.components.truncate(93);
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
