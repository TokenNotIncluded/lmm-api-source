// Owner-only archival fixtures in disposable SQLx databases. The parent imports
// its billing crate as fixture_billing so unit and integration tests share this
// exact receipt construction. This is never an admission path or a migration.
use super::fixture_billing::{
    charging::{Change, Ledger, LedgerCommand, Request, Source},
    transactional_ledger::TransactionalLedger,
};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

pub async fn seed_reserved_subscription(
    owner: &PgPool,
    secret: &str,
    request: &Request,
    worker: &[u8; 32],
    subscription_id: i64,
) {
    assert!(request.price.user_trust.is_none());
    assert!(request.price.image.is_none() && request.price.audio.is_none());
    assert_ne!(*worker, [0; 32]);
    let mut tx = owner.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *tx)
        .await
        .unwrap();
    let is_owner: bool = sqlx::query_scalar(
        "SELECT current_user=pg_get_userbyid(relowner) FROM pg_class \
         WHERE oid='core_charging.requests'::regclass",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert!(
        is_owner,
        "archival fixtures require the disposable database owner"
    );
    let (actor_user_id, key_id, owner_account_id): (i64, i64, i64) = sqlx::query_as(
        "SELECT user_id,id,owner_account_id FROM core_identity.credentials \
         WHERE digest=$1 AND kind='api_key'",
    )
    .bind(Sha256::digest(secret.as_bytes()).to_vec())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let payer_account_id: i64 = sqlx::query_scalar(
        "SELECT account_id FROM core_charging.subscriptions WHERE id=$1 FOR SHARE",
    )
    .bind(subscription_id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(payer_account_id, owner_account_id);
    let at: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let (start, end): (i64, i64) =
        sqlx::query_as("SELECT start_at,end_at FROM core_charging.subscription_window($1,$2)")
            .bind(subscription_id)
            .bind(at)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    // The ordinary INSERT keeps every constraint and trigger, including the
    // immutable reset-generation binding. Never repair an existing receipt.
    sqlx::query(
        "INSERT INTO core_charging.requests(\
         id,actor_user_id,key_id,owner_account_id,payer_account_id,\
         fingerprint,worker_digest,spec_digest,price,\
         source_subscription_id,source_start,source_end,\
         authorized_at,lease_until,hard_deadline,state,reserved) \
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,'reserved',$16)",
    )
    .bind(&request.id)
    .bind(actor_user_id)
    .bind(key_id)
    .bind(owner_account_id)
    .bind(payer_account_id)
    .bind(request.fingerprint.to_vec())
    .bind(Sha256::digest(worker).to_vec())
    .bind(Sha256::digest(serde_json::to_vec(request).unwrap()).to_vec())
    .bind(serde_json::to_value(&request.price).unwrap())
    .bind(subscription_id)
    .bind(start)
    .bind(end)
    .bind(at)
    .bind(at + request.lease_seconds)
    .bind(at + request.maximum_seconds)
    .bind(request.reserve)
    .execute(&mut *tx)
    .await
    .unwrap();
    let tag = format!("reserve:{}", request.reserve);
    let operation_id =
        Sha256::digest(serde_json::to_vec(&("core-charging-v1", &request.id, &tag)).unwrap())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
    // Use the real adapter for the original reserve receipt. Subsequent exact
    // replay, start, settlement and refund use the ordinary Charging methods.
    TransactionalLedger
        .apply(
            &mut tx,
            LedgerCommand {
                operation_id,
                request_id: request.id.clone(),
                actor_user_id,
                key_id: Some(key_id),
                oauth_source: None,
                owner_account_id,
                payer_account_id,
                price_version: request.price.version.clone(),
                source: Source::Subscription {
                    id: subscription_id,
                    start,
                    end,
                },
                change: Change::Reserve {
                    total: request.reserve,
                },
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
}
