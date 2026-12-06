//! Independent snapshots for the exact Core91 affinity upgrade fixture.
use lmm_core::core_schema::{self, UpgradeRequest};
use sha2::{Digest, Sha256};
use sqlx::{Connection, PgConnection};

pub fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

pub async fn catalog(c: &mut PgConnection) -> Vec<u8> {
    let rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(
        core_schema::schema_manifest().catalog.query_utf8,
    ))
    .fetch_all(c)
    .await
    .unwrap();
    let mut hash = Sha256::new();
    for row in rows {
        hash.update((row.len() as u64).to_be_bytes());
        hash.update(row.as_bytes());
    }
    hash.finalize().to_vec()
}

pub async fn engine_offline_boundary(request: &UpgradeRequest) {
    let mut control = PgConnection::connect(&std::env::var("DATABASE_URL").unwrap())
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE datid::bigint=$1")
                    .bind(i64::from(request.database.oid))
                    .fetch_one(&mut control)
                    .await
                    .unwrap();
            if count == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

pub async fn snapshot(c: &mut PgConnection) -> (Vec<u8>, serde_json::Value, Option<i64>) {
    let rows: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT to_jsonb(t) FROM core_channels.affinity_cache t ORDER BY key_sha256",
    )
    .fetch_all(&mut *c)
    .await
    .unwrap();
    let data = Sha256::digest(serde_json::to_vec(&rows).unwrap()).to_vec();
    let permissions: serde_json::Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(fact ORDER BY fact::text),'[]'::jsonb) FROM (
           SELECT jsonb_build_array('relation',n.nspname,c.relname,c.relowner,c.relacl) fact
           FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
           WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND left(n.nspname,3)<>'pg_'
           UNION ALL SELECT jsonb_build_array('column',a.attrelid,a.attnum,a.attacl)
           FROM pg_attribute a JOIN pg_class c ON c.oid=a.attrelid JOIN pg_namespace n ON n.oid=c.relnamespace
           WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND left(n.nspname,3)<>'pg_' AND a.attnum>0
           UNION ALL SELECT jsonb_build_array('function',p.oid,p.proowner,p.proacl)
           FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace
           WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND left(n.nspname,3)<>'pg_'
           UNION ALL SELECT jsonb_build_array('namespace',oid,nspowner,nspacl) FROM pg_namespace
           WHERE nspname NOT IN ('pg_catalog','information_schema') AND left(nspname,3)<>'pg_'
           UNION ALL SELECT jsonb_build_array('default',defaclrole,defaclnamespace,defaclobjtype,defaclacl)
           FROM pg_default_acl
         ) facts",
    )
    .fetch_one(&mut *c)
    .await
    .unwrap();
    let active = sqlx::query_scalar(
        "SELECT config_version FROM public.routing_active_release WHERE singleton",
    )
    .fetch_one(c)
    .await
    .unwrap();
    (data, permissions, active)
}
