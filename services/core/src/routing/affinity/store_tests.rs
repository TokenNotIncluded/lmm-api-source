use super::*;
use crate::{core_schema, test_runtime::RuntimeRole};
use serde_json::{Value, json};
use std::time::Duration;

fn binding(key: u8, max_entries: usize) -> Binding {
    Binding {
        key: [key; 32],
        rule: "capacity".into(),
        ttl: 3600,
        max_entries,
        skip_retry: false,
        switch_on_success: true,
        keep_invalid: false,
        preserve: false,
    }
}
fn document(version: i64, policy: Option<(bool, usize)>) -> Value {
    let mut document = json!({
        "version": version, "groups": [], "upstreams": [], "routes": [], "aliases": []
    });
    if let Some((enabled, capacity)) = policy {
        document["channel_affinity"] = json!({
            "enabled": enabled, "max_entries": capacity, "default_ttl_seconds": 3600,
            "switch_on_success": true, "keep_on_channel_disabled": false, "rules": []
        });
    }
    document
}
async fn publish(
    c: &mut PgConnection,
    version: i64,
    previous: Option<i64>,
    policy: Option<(bool, usize)>,
    entry: u8,
) -> sqlx::Result<()> {
    let routing = document(version, policy);
    let pricing = json!({"version": 1, "rules": []});
    match entry {
        0 => {
            sqlx::query("SELECT public.routing_stage_prices($1)")
                .bind(&pricing)
                .execute(&mut *c)
                .await?;
            sqlx::query("SELECT public.routing_publish_config($1,1,$2,$3)")
                .bind(&routing)
                .bind(previous)
                .bind(previous.map(|_| 1_i64))
                .execute(c)
                .await?;
        }
        1 => {
            sqlx::query("SELECT public.routing_control_publish($1,$2,$3,$4)")
                .bind(&routing)
                .bind(&pricing)
                .bind(previous)
                .bind(previous.map(|_| 1_i64))
                .execute(c)
                .await?;
        }
        _ => {
            sqlx::query("SELECT public.routing_control_publish($1,$2,'{}'::jsonb,$3,$4)")
                .bind(&routing)
                .bind(&pricing)
                .bind(previous)
                .bind(previous.map(|_| 1_i64))
                .execute(c)
                .await?;
        }
    }
    Ok(())
}
async fn keys(pool: &PgPool) -> Vec<Vec<u8>> {
    sqlx::query_scalar("SELECT key_sha256 FROM core_channels.affinity_cache ORDER BY key_sha256")
        .fetch_all(pool)
        .await
        .unwrap()
}
async fn seed(pool: &PgPool, capacity: usize) {
    for key in 1..=3 {
        success(pool, &binding(key, capacity), 1, &[7; 32])
            .await
            .unwrap();
    }
    // Ties are resolved by key, independent of the host clock's precision.
    sqlx::query("UPDATE core_channels.affinity_cache SET touched_at='2026-01-01T00:00:00Z'")
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test(migrations = false)]
async fn publication_paths_trim_immediately_and_rollback_cache_with_release(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let runtime = RuntimeRole::create(&pool).await;
    runtime.optional("core_model").await;
    seed(&pool, 3).await;
    assert_eq!(keys(&pool).await.len(), 3);

    for entry in 0..=2 {
        let previous = if entry == 0 {
            None
        } else {
            Some(i64::from(entry))
        };
        let version = i64::from(entry) + 1;
        let mut tx = pool.begin().await.unwrap();
        publish(&mut tx, version, previous, Some((true, 1)), entry)
            .await
            .unwrap();
        let retained: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT key_sha256 FROM core_channels.affinity_cache ORDER BY key_sha256",
        )
        .fetch_all(&mut *tx)
        .await
        .unwrap();
        assert_eq!(retained, vec![vec![1; 32]]);
        tx.rollback().await.unwrap();
        assert_eq!(keys(&pool).await.len(), 3);

        // Keep the larger published policy for the next entry point's rollback.
        let mut tx = if entry == 0 {
            pool.begin().await.unwrap()
        } else {
            runtime.pool.begin().await.unwrap()
        };
        publish(&mut tx, version, previous, Some((true, 3)), entry)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    let mut tx = runtime.pool.begin().await.unwrap();
    publish(&mut tx, 4, Some(3), Some((true, 1)), 2)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(keys(&pool).await, vec![vec![1; 32]]);
    // Existing hits and new completions carry the older, larger binding.
    for key in [1, 4, 4, 5] {
        success(&runtime.pool, &binding(key, 3), 1, &[7; 32])
            .await
            .unwrap();
        assert_eq!(keys(&pool).await.len(), 1);
    }
    runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn bootstrap_disabled_and_removed_affinity_have_distinct_capacity(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let runtime = RuntimeRole::create(&pool).await;
    runtime.optional("core_model").await;
    let published: Option<i32> = sqlx::query_scalar("SELECT public.routing_affinity_capacity()")
        .fetch_one(&runtime.pool)
        .await
        .unwrap();
    assert_eq!(published, None);
    for key in 1..=3 {
        success(&runtime.pool, &binding(key, 2), 1, &[7; 32])
            .await
            .unwrap();
    }
    assert_eq!(keys(&pool).await.len(), 2);

    for (version, policy) in [(1, Some((false, 3))), (2, None)] {
        let mut tx = runtime.pool.begin().await.unwrap();
        publish(
            &mut tx,
            version,
            (version > 1).then_some(version - 1),
            policy,
            2,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert!(keys(&pool).await.is_empty());
        success(&runtime.pool, &binding(9, 3), 1, &[7; 32])
            .await
            .unwrap();
        assert!(keys(&pool).await.is_empty());
        let published: Option<i32> =
            sqlx::query_scalar("SELECT public.routing_affinity_capacity()")
                .fetch_one(&runtime.pool)
                .await
                .unwrap();
        assert_eq!(published, Some(0));
    }
    // Invalid direct SQL cannot install a policy the runtime cannot honor.
    for capacity in [0, 1_000_001] {
        let mut tx = pool.begin().await.unwrap();
        let error = publish(&mut tx, 3, Some(2), Some((true, capacity)), 0)
            .await
            .unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("22023")
        );
        tx.rollback().await.unwrap();
    }
    runtime.cleanup().await;
}

async fn wait_for_affinity_waiter(pool: &PgPool, pid: Option<i32>) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM pg_locks WHERE locktype='advisory'
                 AND classid=730814197 AND objid=193617101 AND NOT granted
                 AND ($1::integer IS NULL OR pid=$1))",
            )
            .bind(pid)
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("a writer or publisher must wait on the shared affinity lock");
}

#[sqlx::test(migrations = false)]
async fn snapshot_publication_retries_atomically_after_a_cache_writer(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let runtime = RuntimeRole::create(&pool).await;
    runtime.optional("core_model").await;
    let mut initial = runtime.pool.begin().await.unwrap();
    publish(&mut initial, 1, None, Some((true, 3)), 2)
        .await
        .unwrap();
    initial.commit().await.unwrap();
    success(&runtime.pool, &binding(1, 3), 1, &[7; 32])
        .await
        .unwrap();

    let mut publisher = runtime.pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *publisher)
        .await
        .unwrap();
    let capacity: i32 = sqlx::query_scalar("SELECT public.routing_affinity_capacity()")
        .fetch_one(&mut *publisher)
        .await
        .unwrap();
    assert_eq!(capacity, 3);
    success(&runtime.pool, &binding(2, 3), 1, &[7; 32])
        .await
        .unwrap();
    let error = publish(&mut publisher, 2, Some(1), Some((true, 1)), 2)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("40001")
    );
    publisher.rollback().await.unwrap();
    let version: i64 = sqlx::query_scalar(
        "SELECT config_version FROM public.routing_active_release WHERE singleton",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(version, 1);
    assert_eq!(keys(&pool).await, vec![vec![1; 32], vec![2; 32]]);

    // The same snapshot-based caller succeeds with a fresh complete snapshot.
    let mut retry = runtime.pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *retry)
        .await
        .unwrap();
    publish(&mut retry, 2, Some(1), Some((true, 1)), 2)
        .await
        .unwrap();
    retry.commit().await.unwrap();
    assert_eq!(keys(&pool).await, vec![vec![2; 32]]);
    runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn publication_and_old_request_completion_serialize_in_both_orders(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let runtime = RuntimeRole::create(&pool).await;
    runtime.optional("core_model").await;
    let writers = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .after_connect(|c, _| {
            Box::pin(async move {
                sqlx::query(
                    "SET SESSION CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL REPEATABLE READ",
                )
                .execute(c)
                .await?;
                Ok(())
            })
        })
        .connect_with((*runtime.pool.connect_options()).clone())
        .await
        .unwrap();
    seed(&pool, 3).await;
    let mut publisher = pool.begin().await.unwrap();
    publish(&mut publisher, 1, None, Some((true, 1)), 0)
        .await
        .unwrap();
    let writer_pool = writers.clone();
    let writer =
        tokio::spawn(async move { success(&writer_pool, &binding(4, 3), 1, &[7; 32]).await });
    wait_for_affinity_waiter(&pool, None).await;
    publisher.commit().await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), writer)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(keys(&pool).await, vec![vec![4; 32]]);

    let mut gate = pool.begin().await.unwrap();
    lock(&mut gate).await.unwrap();
    let writer_pool = writers.clone();
    let writer =
        tokio::spawn(async move { success(&writer_pool, &binding(5, 3), 1, &[7; 32]).await });
    wait_for_affinity_waiter(&pool, None).await;
    // Queue the publisher after the writer. Writers never wait on the pointer's
    // row lock, so this lock order cannot form a publication/writer deadlock.
    let publish_pool = pool.clone();
    let publisher = tokio::spawn(async move {
        let mut tx = publish_pool.begin().await.unwrap();
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        publish(&mut tx, 2, Some(1), Some((false, 3)), 2)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        pid
    });
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_locks WHERE locktype='advisory'
                 AND classid=730814197 AND objid=193617101 AND NOT granted",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            if waiting == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    gate.commit().await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), writer)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), publisher)
        .await
        .unwrap()
        .unwrap();
    assert!(keys(&pool).await.is_empty());
    writers.close().await;
    runtime.cleanup().await;
}
