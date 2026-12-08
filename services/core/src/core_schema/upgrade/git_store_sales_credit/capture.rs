//! Explicit GitHub-hosted, SQLx-owned database measurement. This test never
//! accepts a proposal or connects to a deployment database.
use super::*;
use crate::core_schema as schema;
use sqlx::PgPool;
use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt, path::PathBuf};

async fn capture(pool: PgPool, name: &str, variant: usize) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let destination =
        PathBuf::from(std::env::var("LMM_GIT_STORE_SALES_CREDIT_CAPTURE_DIR").unwrap());
    assert!(destination.is_absolute());
    let destination = destination
        .canonicalize()
        .unwrap()
        .join(format!("{name}.json"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(destination)
        .unwrap();
    let version: i32 = sqlx::query_scalar("SELECT current_setting('server_version_num')::int")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!((180_000..190_000).contains(&version));
    let mut manifest = serde_json::to_vec(&schema::schema_manifest()).unwrap();
    manifest.push(b'\n');
    let mut predecessor = schema::schema_manifest();
    predecessor.components.truncate(93);
    let mut previous = serde_json::to_vec(&predecessor).unwrap();
    previous.push(b'\n');
    assert_eq!(hex(Sha256::digest(previous)), ENGINE.predecessor_manifest);
    assert_eq!(COMPONENTS.len(), 94);
    assert_eq!(COMPONENTS[93].0, "git-store-sales-credit");
    let mut tx = pool.begin().await.unwrap();
    for (_, ddl) in &COMPONENTS[..93] {
        sqlx::raw_sql(*ddl).execute(&mut *tx).await.unwrap();
    }
    for ddl in [
        schema::CONTRACT,
        schema::UPGRADE_METADATA,
        schema::ADDITIVE_UPGRADE_METADATA,
        schema::LEDGER_REVISION_METADATA,
        schema::CONSOLE_REVISION_METADATA,
        schema::OFFLINE_REVISION_METADATA,
    ] {
        sqlx::raw_sql(ddl).execute(&mut *tx).await.unwrap();
    }
    IdentityStore::record_schema_contract(&mut tx)
        .await
        .unwrap();
    crate::identity::grants::record_schema_contract(&mut tx)
        .await
        .unwrap();
    for (component, ddl) in &COMPONENTS[..93] {
        sqlx::query("INSERT INTO core_meta.component_contract(name,fingerprint) VALUES($1,$2)")
            .bind(component)
            .bind(Sha256::digest(ddl.as_bytes()).to_vec())
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    let baseline = schema::catalog(&mut tx).await.unwrap();
    assert_eq!(hex(&baseline), PREDECESSOR);
    sqlx::query("INSERT INTO core_meta.runtime_contract(catalog_fingerprint) VALUES($1)")
        .bind(&baseline)
        .execute(&mut *tx)
        .await
        .unwrap();
    let mut optional = BTreeMap::new();
    let options = [
        (
            "ssmcp_relay_billing.sql",
            crate::ssmcp_relay::SCHEMA,
            variant > 0,
        ),
        (
            "ssmcp_relay_oidc_profile.sql",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/schema/ssmcp_relay_oidc_profile.sql"
            )),
            matches!(variant, 2 | 4),
        ),
        (
            "ssmcp_relay_store.sql",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/schema/ssmcp_relay_store.sql"
            )),
            matches!(variant, 3 | 4),
        ),
    ];
    for (path, ddl, apply) in options {
        if apply {
            sqlx::raw_sql(ddl).execute(&mut *tx).await.unwrap();
            optional.insert(path, hex(Sha256::digest(ddl.as_bytes())));
        }
    }
    let observed_prior = hex(schema::catalog(&mut tx).await.unwrap());
    let expected_prior = if variant == 0 {
        PREDECESSOR
    } else {
        OPTIONAL_PREDECESSORS[variant - 1]
    };
    assert_eq!(
        observed_prior, expected_prior,
        "predecessor optional catalog changed"
    );
    let old_tables: Vec<String> = sqlx::query_scalar("SELECT format('%I.%I',n.nspname,c.relname) FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname NOT IN('pg_catalog','information_schema') AND left(n.nspname,3)<>'pg_' AND c.relkind='r' ORDER BY 1")
        .fetch_all(&mut *tx).await.unwrap();
    let old_sequences: Vec<String> = sqlx::query_scalar("SELECT format('%I.%I',n.nspname,c.relname) FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname NOT IN('pg_catalog','information_schema') AND left(n.nspname,3)<>'pg_' AND c.relkind='S' ORDER BY 1")
        .fetch_all(&mut *tx).await.unwrap();
    let before = request_operations::preservation::data_projected(
        &mut tx,
        &old_tables,
        &old_sequences,
        false,
    )
    .await
    .unwrap();
    sqlx::raw_sql(COMPONENTS[93].1)
        .execute(&mut *tx)
        .await
        .unwrap();
    // The offline engine deliberately excludes component/runtime receipts from
    // its data projection. Verify that same preservation rule in this capture.
    sqlx::query("INSERT INTO core_meta.component_contract(name,fingerprint) VALUES($1,$2)")
        .bind(COMPONENTS[93].0)
        .bind(Sha256::digest(COMPONENTS[93].1.as_bytes()).to_vec())
        .execute(&mut *tx)
        .await
        .unwrap();
    let after = request_operations::preservation::data_projected(
        &mut tx,
        &old_tables,
        &old_sequences,
        false,
    )
    .await
    .unwrap();
    assert_eq!(before, after);
    let successor = hex(schema::catalog(&mut tx).await.unwrap());
    let record = serde_json::json!({
        "fixture": name,
        "server_version_num": version,
        "component_count": 94,
        "manifest_sha256": hex(Sha256::digest(&manifest)),
        "predecessor_manifest_sha256": ENGINE.predecessor_manifest,
        "predecessor_catalog_sha256": observed_prior,
        "catalog_sha256": successor,
        "catalog_query_sha256": schema::schema_manifest().catalog.query_sha256,
        "optional_sql_sha256": optional,
        "preserved_existing_data": true,
    });
    // SQLx drops this disposable database. Commit only within that fixture so
    // metadata represents the database PostgreSQL actually installed.
    tx.commit().await.unwrap();
    writeln!(file, "{}", serde_json::to_string_pretty(&record).unwrap()).unwrap();
    file.sync_all().unwrap();
}

#[sqlx::test(migrations = false)]
#[ignore = "explicit GitHub-hosted target capture only"]
async fn base(pool: PgPool) {
    capture(pool, "base", 0).await;
}
#[sqlx::test(migrations = false)]
#[ignore = "explicit GitHub-hosted target capture only"]
async fn billing(pool: PgPool) {
    capture(pool, "billing", 1).await;
}
#[sqlx::test(migrations = false)]
#[ignore = "explicit GitHub-hosted target capture only"]
async fn profile(pool: PgPool) {
    capture(pool, "profile", 2).await;
}
#[sqlx::test(migrations = false)]
#[ignore = "explicit GitHub-hosted target capture only"]
async fn billing_store(pool: PgPool) {
    capture(pool, "billing_store", 3).await;
}
#[sqlx::test(migrations = false)]
#[ignore = "explicit GitHub-hosted target capture only"]
async fn profile_store(pool: PgPool) {
    capture(pool, "profile_store", 4).await;
}
