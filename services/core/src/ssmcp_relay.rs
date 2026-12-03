//! Private wallet admission for authenticated SSMCP relay frames.
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    routing::post,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use subtle::ConstantTimeEq;

pub const SCHEMA: &str = include_str!("../schema/ssmcp_relay_billing.sql");

#[derive(Clone)]
struct Relay {
    pool: PgPool,
    credential: [u8; 32],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    subject: String,
    event_id: String,
    uploaded: bool,
    bytes: i64,
}

pub async fn router(pool: PgPool, token: &[u8]) -> std::io::Result<Router> {
    let ready: bool = sqlx::query_scalar(
        "SELECT coalesce(has_function_privilege(
            to_regprocedure('core_ssmcp_relay.reserve(text,text,boolean,bigint)'), 'EXECUTE'
        ), false)",
    )
    .fetch_one(&pool)
    .await
    .unwrap_or(false);
    if !ready {
        return Err(std::io::Error::other(
            "SSMCP relay billing schema is unavailable",
        ));
    }
    Ok(Router::new()
        .route("/internal/ssmcp-relay/v1/reserve", post(reserve))
        .layer(DefaultBodyLimit::max(1024))
        .with_state(Relay {
            pool,
            credential: Sha256::digest(token).into(),
        }))
}

async fn reserve(
    State(relay): State<Relay>,
    headers: HeaderMap,
    Json(frame): Json<Frame>,
) -> StatusCode {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let Some(token) = values
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return StatusCode::UNAUTHORIZED;
    };
    let digest: [u8; 32] = Sha256::digest(token.as_bytes()).into();
    if values.next().is_some() || !bool::from(digest.ct_eq(&relay.credential)) {
        return StatusCode::UNAUTHORIZED;
    }

    let result: Result<i32, sqlx::Error> =
        sqlx::query_scalar("SELECT core_ssmcp_relay.reserve($1,$2,$3,$4)")
            .bind(frame.subject)
            .bind(frame.event_id)
            .bind(frame.uploaded)
            .bind(frame.bytes)
            .fetch_one(&relay.pool)
            .await;
    match result {
        Ok(204) => StatusCode::NO_CONTENT,
        Ok(400) => StatusCode::BAD_REQUEST,
        Ok(402) => StatusCode::PAYMENT_REQUIRED,
        Ok(403) => StatusCode::FORBIDDEN,
        Ok(409) => StatusCode::CONFLICT,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        billing::{
            Credits,
            ledger::{Action, Ledger, Request},
        },
        identity::IdentityStore,
    };
    use axum::{body::Body, http::Request as HttpRequest};
    use serde_json::json;
    use tower::ServiceExt;

    #[sqlx::test(migrations = false)]
    async fn relay_wallet_uses_actual_bytes_and_replays_the_original_event(pool: PgPool) {
        crate::core_schema::init(&pool).await.unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA))
            .execute(&pool)
            .await
            .unwrap();
        let identity = IdentityStore::from_pool(pool.clone());
        let credential = identity.bootstrap_user(31, 0).await.unwrap();
        let wallet = identity
            .authorize(&credential.secret)
            .await
            .unwrap()
            .owner_account_id;
        let ledger = Ledger::from_pool(pool.clone());
        ledger.open_wallet(wallet).await.unwrap();
        ledger
            .execute(&Request {
                scope: "relay-test".into(),
                operation_key: "seed".into(),
                actor_user_id: Some(31),
                reason: "Synthetic relay balance".into(),
                action: Action::Gift {
                    account_id: wallet,
                    amount_units: Credits::try_from(3).unwrap(),
                },
            })
            .await
            .unwrap();
        sqlx::query("INSERT INTO core_ssmcp_relay.tariff VALUES (TRUE, 536870912)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO core_ssmcp_relay.accounts VALUES ('823', 31, TRUE)")
            .execute(&pool)
            .await
            .unwrap();

        const KEY: &str = "independent-fixture-meter-credential-000000";
        let app = router(pool.clone(), KEY.as_bytes()).await.unwrap();
        let send = |subject: &str, event: u64, uploaded, bytes, key: &str| {
            let request = HttpRequest::post("/internal/ssmcp-relay/v1/reserve")
                .header(header::AUTHORIZATION, format!("Bearer {key}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "subject": subject, "event_id": format!("{event:032x}"),
                        "uploaded": uploaded, "bytes": bytes,
                    })
                    .to_string(),
                ))
                .unwrap();
            let app = app.clone();
            async move { app.oneshot(request).await.unwrap().status() }
        };

        assert_eq!(
            send("823", 1, true, 1, "wrong").await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(send("824", 1, true, 1, KEY).await, StatusCode::FORBIDDEN);
        assert_eq!(send("823", 1, true, 1, KEY).await, StatusCode::NO_CONTENT);
        assert_eq!(send("823", 2, true, 1, KEY).await, StatusCode::NO_CONTENT);
        assert_eq!(send("823", 2, true, 1, KEY).await, StatusCode::NO_CONTENT);
        assert_eq!(send("823", 2, true, 2, KEY).await, StatusCode::CONFLICT);
        assert_eq!(send("823", 3, false, 2, KEY).await, StatusCode::NO_CONTENT);
        assert_eq!(send("823", 4, false, 2, KEY).await, StatusCode::NO_CONTENT);
        assert_eq!(ledger.balance(wallet).await.unwrap().available_units, 1);
        assert_eq!(
            send("823", 5, false, 4, KEY).await,
            StatusCode::PAYMENT_REQUIRED
        );
        assert_eq!(ledger.balance(wallet).await.unwrap().available_units, 1);
        let totals: (i64, i64, i64) = sqlx::query_as(
            "SELECT uploaded_bytes, downloaded_bytes, fractional_credits FROM core_ssmcp_relay.traffic",
        ).fetch_one(&pool).await.unwrap();
        assert_eq!(totals, (2, 4, 0));
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM core_ssmcp_relay.reservations WHERE journal_id IS NOT NULL",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(receipts, 2);
    }
}
