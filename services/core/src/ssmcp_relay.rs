//! Private wallet admission for authenticated SSMCP relay frames.
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use subtle::ConstantTimeEq;

use crate::identity::{CredentialKind, IdentityError, IdentityStore};

pub const SCHEMA: &str = include_str!("../schema/ssmcp_relay_billing.sql");
pub(crate) const CATALOG_SHA256: &str =
    "de3e95aebc6121422978d7615268518db883421b20705e85087c2b9484bef9ec";
pub(crate) const GITHUB_CATALOG_SHA256: &str =
    "b446e17aead5aa48f4882e1e0bf3b6643655398c3fb2f12e3a4f6923af29fa7f";

pub(crate) const PROFILE_CATALOG_SHA256: &str =
    "98b1fc90aef3c1549a2f5bd83127964e40bf278563649b7c4d2fe18955ad34da";
pub(crate) const PROFILE_OAUTH_CATALOG_SHA256: &str =
    "bc379a5766012ecd303b832a73035f65db0638da9275edd76ebeb0d06ec5c49c";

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

pub(crate) async fn has_runtime_access(
    connection: &mut sqlx::PgConnection,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT bool_and(coalesce(has_function_privilege(to_regprocedure(fn), 'EXECUTE'), false))
         FROM unnest(ARRAY['core_ssmcp_relay.reserve(text,text,boolean,bigint)',
                          'core_ssmcp_relay.overview(bigint)', 'core_ssmcp_relay.buy(bigint,text)',
                          'core_ssmcp_relay.set_limit(bigint,bigint)']) AS methods(fn)",
    )
    .fetch_one(connection)
    .await
}

pub async fn router(pool: PgPool, token: &[u8]) -> std::io::Result<Router> {
    let mut connection = pool.acquire().await.map_err(std::io::Error::other)?;
    if !has_runtime_access(&mut connection).await.unwrap_or(false) {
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

pub fn browser_router(pool: PgPool) -> Router {
    Router::new()
        .route("/api/ssmcp/traffic", get(overview))
        .route("/api/ssmcp/traffic/purchase", post(buy))
        .route("/api/ssmcp/traffic/sales-limit", post(set_limit))
        .layer(DefaultBodyLimit::max(1024))
        .with_state(pool)
}

async fn session(pool: &PgPool, headers: &HeaderMap) -> Result<i64, StatusCode> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let token = values
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|_| values.next().is_none())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    match IdentityStore::from_pool(pool.clone())
        .authorize(token)
        .await
    {
        Ok(actor) if actor.credential_kind == CredentialKind::Session => Ok(actor.user_id),
        Ok(_) | Err(IdentityError::Forbidden) => Err(StatusCode::FORBIDDEN),
        Err(IdentityError::Storage) => Err(StatusCode::SERVICE_UNAVAILABLE),
        Err(_) => Err(StatusCode::UNAUTHORIZED),
    }
}

async fn overview(State(pool): State<PgPool>, headers: HeaderMap) -> Response {
    let user = match session(&pool, &headers).await {
        Ok(user) => user,
        Err(status) => return status.into_response(),
    };
    match sqlx::query_scalar::<_, Option<Value>>("SELECT core_ssmcp_relay.overview($1)")
        .bind(user)
        .fetch_one(&pool)
        .await
    {
        Ok(Some(value)) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({"success": true, "data": value})),
        )
            .into_response(),
        Ok(None) => StatusCode::FORBIDDEN.into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Purchase {
    operation_key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SalesLimit {
    limit_packs: i64,
}

fn write_response(result: Result<i32, sqlx::Error>) -> StatusCode {
    match result {
        Ok(204) => StatusCode::NO_CONTENT,
        Ok(400) => StatusCode::BAD_REQUEST,
        Ok(402) => StatusCode::PAYMENT_REQUIRED,
        Ok(403) => StatusCode::FORBIDDEN,
        Ok(409) => StatusCode::CONFLICT,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
}

async fn buy(
    State(pool): State<PgPool>,
    headers: HeaderMap,
    Json(body): Json<Purchase>,
) -> StatusCode {
    let user = match session(&pool, &headers).await {
        Ok(user) => user,
        Err(status) => return status,
    };
    write_response(
        sqlx::query_scalar("SELECT core_ssmcp_relay.buy($1,$2)")
            .bind(user)
            .bind(body.operation_key)
            .fetch_one(&pool)
            .await,
    )
}

async fn set_limit(
    State(pool): State<PgPool>,
    headers: HeaderMap,
    Json(body): Json<SalesLimit>,
) -> StatusCode {
    let user = match session(&pool, &headers).await {
        Ok(user) => user,
        Err(status) => return status,
    };
    write_response(
        sqlx::query_scalar("SELECT core_ssmcp_relay.set_limit($1,$2)")
            .bind(user)
            .bind(body.limit_packs)
            .fetch_one(&pool)
            .await,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::billing::{
        Credits,
        ledger::{Action, Ledger, Request},
    };
    use axum::{body::Body, http::Request as HttpRequest};
    use tower::ServiceExt;

    #[sqlx::test(migrations = false)]
    async fn relay_wallet_uses_actual_bytes_and_replays_the_original_event(pool: PgPool) {
        crate::core_schema::init(&pool).await.unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA))
            .execute(&pool)
            .await
            .unwrap();
        crate::core_schema::check(&pool).await.unwrap();
        let identity = IdentityStore::from_pool(pool.clone());
        let token = identity.bootstrap_user(31, 0).await.unwrap();
        let wallet = identity
            .authorize(&token.secret)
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
                    amount_units: Credits::try_from(1_000_000).unwrap(),
                },
            })
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO core_identity.oauth_identities VALUES ('https://github.com','823',31)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let buy = |operation| {
            sqlx::query_scalar::<_, i32>("SELECT core_ssmcp_relay.buy(31,$1)")
                .bind(format!("{operation:032x}"))
                .fetch_one(&pool)
        };
        assert_eq!(buy(1).await.unwrap(), 409);
        let denied: i32 = sqlx::query_scalar("SELECT core_ssmcp_relay.set_limit(31,1)")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(denied, 403);
        sqlx::query("UPDATE core_identity.users SET platform_role='admin' WHERE id=31")
            .execute(&pool)
            .await
            .unwrap();
        let allowed: i32 = sqlx::query_scalar("SELECT core_ssmcp_relay.set_limit(31,1)")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(allowed, 204);

        const KEY: &str = "independent-fixture-meter-credential-000000";
        let app = router(pool.clone(), KEY.as_bytes()).await.unwrap();
        let send = |subject: &str, event: u64, uploaded, bytes, key: &str| {
            let request = HttpRequest::post("/internal/ssmcp-relay/v1/reserve")
                .header(header::AUTHORIZATION, format!("Bearer {key}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({
                    "subject": subject, "event_id": format!("{event:032x}"), "uploaded": uploaded, "bytes": bytes,
                }).to_string()))
                .unwrap();
            let app = app.clone();
            async move { app.oneshot(request).await.unwrap().status() }
        };
        assert_eq!(
            send("823", 1, true, 1, "wrong").await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(send("824", 1, true, 1, KEY).await, StatusCode::FORBIDDEN);
        sqlx::query("INSERT INTO core_ssmcp_relay.traffic VALUES ($1,core_ssmcp_relay.current_month(),1073741823,1073741824)")
            .bind(wallet).execute(&pool).await.unwrap();
        assert_eq!(send("823", 1, true, 1, KEY).await, StatusCode::NO_CONTENT);
        assert_eq!(
            send("823", 2, true, 1, KEY).await,
            StatusCode::PAYMENT_REQUIRED
        );

        let (a, b) = tokio::join!(buy(1), buy(2));
        assert!(matches!((a.unwrap(), b.unwrap()), (204, 409) | (409, 204)));
        let winning =
            sqlx::query_scalar::<_, String>("SELECT operation_key FROM core_ssmcp_relay.orders")
                .fetch_one(&pool)
                .await
                .unwrap();
        let winning = i32::from_str_radix(&winning, 16).unwrap();
        assert_eq!(buy(winning).await.unwrap(), 204);
        assert_eq!(
            ledger.balance(wallet).await.unwrap().available_units,
            500_000
        );
        assert_eq!(send("823", 2, true, 1, KEY).await, StatusCode::NO_CONTENT);
        assert_eq!(send("823", 2, true, 1, KEY).await, StatusCode::NO_CONTENT);
        assert_eq!(send("823", 2, true, 2, KEY).await, StatusCode::CONFLICT);
        assert_eq!(
            send("lmm-31", 3, false, 1, KEY).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(send("lmm-32", 4, true, 1, KEY).await, StatusCode::FORBIDDEN);
        let remaining: i64 =
            sqlx::query_scalar("SELECT remaining_bytes FROM core_ssmcp_relay.paid")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(remaining, 1_073_741_823);
        let browser = browser_router(pool.clone());
        let public = HttpRequest::get("/api/ssmcp/traffic")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            browser.oneshot(public).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        sqlx::query("ALTER TABLE core_ssmcp_relay.sales ADD COLUMN drift integer")
            .execute(&pool)
            .await
            .unwrap();
        assert!(crate::core_schema::check(&pool).await.is_err());
    }
}
