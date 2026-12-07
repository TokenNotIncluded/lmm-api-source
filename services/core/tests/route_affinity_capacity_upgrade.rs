//! Exact Core91 predecessor, rollback, retained rows and bounded runtime grants.
use lmm_core::core_schema::{
    self, UpgradeDatabase, UpgradeError, UpgradeRequest, UpgradeRoles, upgrade_database,
};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, postgres::PgPoolOptions};
#[path = "common/affinity_capacity_fixture.rs"]
mod fixture;
#[path = "common/git_store_predecessor.rs"]
mod git_store_predecessor;
#[path = "../src/hex_codec.rs"]
mod hex_codec;
use fixture::{catalog, engine_offline_boundary, quote, snapshot};
const PROCEDURE: &str = "core-route-affinity-capacity-v1";
const PREDECESSOR: &str =
    include_str!("../src/core_schema/upgrade/registration_options_target.json");
const TARGET: &str = include_str!("../src/core_schema/upgrade/route_affinity_capacity_target.json");

#[sqlx::test(migrations = false)]
async fn route_affinity_capacity_upgrade_from_core91(pool: PgPool) {
    upgrade_from_core91(pool, Some(Some(true)), vec!["1".repeat(64)]).await;
}

#[sqlx::test(migrations = false)]
async fn disabled_affinity_upgrade_discards_predecessor_mappings(pool: PgPool) {
    upgrade_from_core91(pool, Some(Some(false)), vec![]).await;
}

#[sqlx::test(migrations = false)]
async fn omitted_affinity_upgrade_discards_predecessor_mappings(pool: PgPool) {
    upgrade_from_core91(pool, Some(None), vec![]).await;
}

#[sqlx::test(migrations = false)]
async fn bootstrap_affinity_upgrade_preserves_predecessor_mappings(pool: PgPool) {
    upgrade_from_core91(
        pool,
        None,
        (1..=3).map(|n| n.to_string().repeat(64)).collect(),
    )
    .await;
}

async fn upgrade_from_core91(pool: PgPool, policy: Option<Option<bool>>, expected: Vec<String>) {
    let cache_writer = policy.is_some();
    let predecessor: serde_json::Value = serde_json::from_str(PREDECESSOR).unwrap();
    let target: serde_json::Value = serde_json::from_str(TARGET).unwrap();
    let mut manifest = core_schema::schema_manifest();
    manifest.components.truncate(91);
    let mut bytes = serde_json::to_vec(&manifest).unwrap();
    bytes.push(b'\n');
    assert_eq!(
        hex_codec::encode(Sha256::digest(bytes)),
        predecessor["manifest_sha256"]
    );
    let (database, oid, system, version): (String, i64, String, i32) = sqlx::query_as(
        "SELECT datname::text,oid::bigint,(SELECT system_identifier::text FROM pg_control_system()),
         current_setting('server_version_num')::integer FROM pg_database WHERE datname=current_database()",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let id = format!("{:016x}", rand::random::<u64>());
    let roles = UpgradeRoles {
        owner: format!("aff92_o_{id}"),
        installer: format!("aff92_i_{id}"),
        runtime: format!("aff92_r_{id}"),
        extensions: format!("aff92_e_{id}"),
    };
    let password = format!("synthetic-{id}");
    let installer = quote(&roles.installer);
    let owner = quote(&roles.owner);
    let runtime = quote(&roles.runtime);
    let extensions = quote(&roles.extensions);
    let quoted_database = quote(&database);
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE ROLE {owner} NOLOGIN;
         CREATE ROLE {installer} LOGIN NOINHERIT PASSWORD '{password}';
         CREATE ROLE {runtime} NOLOGIN;
         CREATE ROLE {extensions} NOLOGIN;
         GRANT {owner} TO {installer} WITH INHERIT FALSE, SET TRUE;
         ALTER DATABASE {quoted_database} OWNER TO {owner};
         REVOKE CONNECT,CREATE,TEMP ON DATABASE {quoted_database} FROM PUBLIC;
         GRANT CONNECT ON DATABASE {quoted_database} TO {installer};
         REVOKE EXECUTE ON FUNCTION pg_catalog.pg_control_system() FROM PUBLIC;
         GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO {owner};"
    )))
    .execute(&pool)
    .await
    .unwrap();
    let installed = (*pool.connect_options())
        .clone()
        .username(&roles.installer)
        .password(&password);
    let owner_pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(installed.clone().options([("role", roles.owner.as_str())]))
        .await
        .unwrap();
    core_schema::init(&owner_pool).await.unwrap();
    let mut tx = owner_pool.begin().await.unwrap();
    git_store_predecessor::restore_core92(&mut tx).await;
    // Synthetic fixture only: authenticate the complete reconstructed Core91
    // catalog against its frozen target before invoking the public upgrader.
    sqlx::raw_sql(
        "DROP TRIGGER routing_affinity_capacity ON public.routing_active_release;
        DROP FUNCTION core_channels.apply_affinity_capacity();
        DROP FUNCTION core_channels.enforce_affinity_capacity();
        DROP FUNCTION public.routing_affinity_lock();
        DROP FUNCTION public.routing_affinity_capacity();
        DROP TABLE core_channels.affinity_writes;
        DROP TABLE core_meta.route_affinity_capacity_upgrades;
        DELETE FROM core_meta.component_contract WHERE name='route-affinity-capacity';",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    let catalog = catalog(&mut tx).await;
    assert_eq!(hex_codec::encode(&catalog), predecessor["catalog_sha256"]);
    let components: std::collections::BTreeMap<String, String> =
        sqlx::query_as("SELECT name,encode(fingerprint,'hex') FROM core_meta.component_contract")
            .fetch_all(&mut *tx)
            .await
            .unwrap()
            .into_iter()
            .collect();
    let expected_components: std::collections::BTreeMap<String, String> = manifest
        .components
        .into_iter()
        .map(|c| (c.name.to_owned(), c.raw_schema_sha256))
        .collect();
    assert_eq!(components, expected_components);
    sqlx::query("UPDATE core_meta.runtime_contract SET catalog_fingerprint=$1 WHERE singleton")
        .bind(catalog)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "GRANT USAGE ON SCHEMA core_channels TO {runtime};
         ALTER DEFAULT PRIVILEGES IN SCHEMA core_meta GRANT SELECT ON TABLES TO {runtime};
         INSERT INTO core_console.options(key,value,revision) VALUES('Notice','Keep this notice',7);
         INSERT INTO core_channels.affinity_cache(key_sha256,rule_name,channel_id,binding_sha256,expires_at,touched_at)
             SELECT decode(repeat(n::text,64),'hex'),'kept',1,decode(repeat('a',64),'hex'),
                    '2030-01-01T00:00:00Z','2026-01-01T00:00:00Z' FROM generate_series(1,3) n;"
    )))
    .execute(&mut *tx)
    .await
    .unwrap();
    if cache_writer {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT,INSERT,DELETE ON core_channels.affinity_cache TO {runtime};
             GRANT UPDATE(rule_name,channel_id,binding_sha256,expires_at,touched_at)
                 ON core_channels.affinity_cache TO {runtime};"
        )))
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    if let Some(policy) = policy {
        let mut document = serde_json::json!({
            "version": 1, "groups": [], "upstreams": [], "routes": [], "aliases": []
        });
        if let Some(enabled) = policy {
            document["channel_affinity"] = serde_json::json!({
                "enabled": enabled, "max_entries": 1, "default_ttl_seconds": 3600,
                "switch_on_success": true, "keep_on_channel_disabled": false, "rules": []
            });
        }
        sqlx::query("SELECT public.routing_control_publish($1,$2,NULL,NULL)")
            .bind(document)
            .bind(serde_json::json!({"version":1,"rules":[]}))
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    let baseline = snapshot(&mut tx).await;
    tx.commit().await.unwrap();
    owner_pool.close().await;
    pool.close().await;

    let request = UpgradeRequest {
        version: 1,
        procedure: PROCEDURE.into(),
        upgrade_id: format!("affinity-92-{id}"),
        database: UpgradeDatabase {
            name: database.clone(),
            oid: oid.try_into().unwrap(),
            system_identifier: system,
            server_version_num: version.try_into().unwrap(),
        },
        roles,
        predecessor_manifest_sha256: predecessor["manifest_sha256"].as_str().unwrap().into(),
        predecessor_catalog_sha256: predecessor["catalog_sha256"].as_str().unwrap().into(),
        successor_manifest_sha256: target["manifest_sha256"].as_str().unwrap().into(),
    };
    let mut url = reqwest::Url::parse(&std::env::var("DATABASE_URL").unwrap()).unwrap();
    url.set_path(&database);
    url.set_username(&request.roles.installer).unwrap();
    url.set_password(Some(&password)).unwrap();
    engine_offline_boundary(&request).await;
    // The existing owner-only receipt guard fails after installing the new DDL
    // and pruning cache rows, exercising real transaction rollback without a hook.
    let failed = upgrade_database(url.as_str(), request.clone()).await;
    assert!(matches!(
        failed,
        Err(UpgradeError::Rejected(
            "ROUTE_AFFINITY_CAPACITY_RECEIPT_PRIVILEGES_INVALID"
        ))
    ));
    let inspect = PgPoolOptions::new()
        .connect_with(
            installed
                .clone()
                .options([("role", request.roles.owner.as_str())]),
        )
        .await
        .unwrap();
    let mut c = inspect.acquire().await.unwrap();
    assert_eq!(
        hex_codec::encode(fixture::catalog(&mut c).await),
        predecessor["catalog_sha256"]
    );
    assert_eq!(snapshot(&mut c).await, baseline);
    let original: (i64, bool, Option<i64>) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM core_channels.affinity_cache),
                to_regprocedure('public.routing_affinity_capacity()') IS NULL,
                (SELECT config_version FROM public.routing_active_release WHERE singleton)",
    )
    .fetch_one(&mut *c)
    .await
    .unwrap();
    assert_eq!(original, (3, true, policy.is_some().then_some(1)));
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "ALTER DEFAULT PRIVILEGES IN SCHEMA core_meta REVOKE SELECT ON TABLES FROM {runtime}"
    )))
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);
    inspect.close().await;
    let mut committed_state = None;
    for expected in ["committed", "already_committed"] {
        engine_offline_boundary(&request).await;
        let report = upgrade_database(url.as_str(), request.clone())
            .await
            .unwrap();
        assert_eq!(report.status, expected);
        assert_eq!(report.components, 92);
        let inspect = PgPoolOptions::new()
            .connect_with(
                installed
                    .clone()
                    .options([("role", request.roles.owner.as_str())]),
            )
            .await
            .unwrap();
        let mut c = inspect.acquire().await.unwrap();
        let receipt: serde_json::Value = sqlx::query_scalar(
            "SELECT to_jsonb(t) FROM core_meta.route_affinity_capacity_upgrades t",
        )
        .fetch_one(&mut *c)
        .await
        .unwrap();
        let fence_xmin: String =
            sqlx::query_scalar("SELECT xmin::text FROM core_channels.affinity_writes")
                .fetch_one(&mut *c)
                .await
                .unwrap();
        let state = (snapshot(&mut c).await, receipt, fence_xmin);
        if let Some(committed) = &committed_state {
            assert_eq!(
                &state, committed,
                "request replay must not mutate data or the fence"
            );
        } else {
            committed_state = Some(state);
        }
        drop(c);
        inspect.close().await;
    }
    let owner_pool = PgPoolOptions::new()
        .connect_with(installed.options([("role", request.roles.owner.as_str())]))
        .await
        .unwrap();
    // This procedure still targets its frozen Core92 catalog. Current Core93
    // startup correctly requires the separate Git store suffix afterwards.
    assert!(core_schema::check(&owner_pool).await.is_err());
    let mut current = owner_pool.acquire().await.unwrap();
    assert_eq!(
        hex_codec::encode(fixture::catalog(&mut current).await),
        target["catalog_sha256"]
    );
    drop(current);
    let survivors: Vec<String> = sqlx::query_scalar(
        "SELECT encode(key_sha256,'hex') FROM core_channels.affinity_cache ORDER BY key_sha256",
    )
    .fetch_all(&owner_pool)
    .await
    .unwrap();
    assert_eq!(survivors, expected);
    let receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM core_meta.route_affinity_capacity_upgrades")
            .fetch_one(&owner_pool)
            .await
            .unwrap();
    assert_eq!(receipts, 1);
    let notice: (String, i64) =
        sqlx::query_as("SELECT value,revision FROM core_console.options WHERE key='Notice'")
            .fetch_one(&owner_pool)
            .await
            .unwrap();
    assert_eq!(notice, ("Keep this notice".into(), 7));
    let bounded: bool = sqlx::query_scalar(
        "SELECT (has_function_privilege($1,'public.routing_affinity_capacity()','EXECUTE')=$3)
                AND (has_function_privilege($1,'public.routing_affinity_lock()','EXECUTE')=$3)
                AND NOT has_function_privilege($1,'public.routing_affinity_capacity()','EXECUTE WITH GRANT OPTION')
                AND NOT has_function_privilege($1,'public.routing_affinity_lock()','EXECUTE WITH GRANT OPTION')
                AND NOT has_function_privilege($2,'public.routing_affinity_capacity()','EXECUTE')
                AND NOT has_function_privilege($2,'public.routing_affinity_lock()','EXECUTE')
                AND NOT has_table_privilege($1,'core_channels.affinity_writes','SELECT,INSERT,UPDATE,DELETE')
                AND NOT has_function_privilege($1,'core_channels.enforce_affinity_capacity()','EXECUTE')
                AND NOT has_function_privilege($1,'core_channels.apply_affinity_capacity()','EXECUTE')
                AND NOT has_table_privilege($1,'core_channels.affinity_cache','TRUNCATE,TRIGGER,REFERENCES')
                AND NOT has_column_privilege($1,'core_channels.affinity_cache','key_sha256','UPDATE')
                AND NOT EXISTS(SELECT FROM pg_proc p
                  CROSS JOIN LATERAL aclexplode(coalesce(p.proacl,acldefault('f',p.proowner))) acl
                  WHERE p.oid IN ('public.routing_affinity_capacity()'::regprocedure,'public.routing_affinity_lock()'::regprocedure)
                    AND acl.grantee=0 AND acl.privilege_type='EXECUTE')
                AND NOT has_table_privilege($1,'core_meta.route_affinity_capacity_upgrades','SELECT')",
    )
    .bind(&request.roles.runtime)
    .bind(&request.roles.extensions)
    .bind(cache_writer)
    .fetch_one(&owner_pool)
    .await
    .unwrap();
    assert!(bounded);
}
