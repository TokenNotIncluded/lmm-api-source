//! Read-only token price discovery. A model selector can only narrow the key's
//! catalog. No requested group, caller-supplied price or spend authority.
use super::*;
use crate::{
    billing::charging::key_quota_snapshot,
    identity::{AUTOMATIC_ROUTING_SELECTION, routing_group_names_in_transaction},
    model_http::pricing::PricingModel,
    pricing_http::PricingHttp,
};
use axum::extract::{RawQuery, rejection::ExtensionRejection};

#[derive(Debug)]
enum Error {
    Invalid,
    NotFound,
    Forbidden,
    Unavailable,
    Key(Failure),
}
impl From<sqlx::Error> for Error {
    fn from(_: sqlx::Error) -> Self {
        Self::Unavailable
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Invalid => (StatusCode::BAD_REQUEST, "invalid model query"),
            Self::NotFound => (StatusCode::NOT_FOUND, "model not available"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "pricing forbidden"),
            Self::Unavailable | Self::Key(Failure::Unavailable) => {
                (StatusCode::SERVICE_UNAVAILABLE, "pricing unavailable")
            }
            Self::Key(failure) => return failure.into_response(),
        };
        no_store((status, Json(json!({"success":false,"message":message}))).into_response())
    }
}

fn selector(query: Option<&str>) -> Result<Option<String>, Error> {
    let Some(raw) = query.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if !raw.starts_with("model=") || raw.contains('&') || raw.len() > 6 + 3 * 512 {
        return Err(Error::Invalid);
    }
    let (_, value) = form_urlencoded::parse(raw.as_bytes())
        .next()
        .ok_or(Error::Invalid)?;
    let model = value.trim();
    if model.len() > 512 || model.contains(char::is_control) || model.contains('\u{fffd}') {
        return Err(Error::Invalid);
    }
    Ok((!model.is_empty()).then(|| model.to_owned()))
}

// Preserve the gateway's exact USD rates. The current tariff already includes
// its group multiplier. There is no additional legacy trust adjustment.
fn entry(model: PricingModel) -> Value {
    let mut row = json!({
        "pricing_schema_version":2,"model":model.model,"group":model.group,
        "currency":"USD","trust_discount_ratio":1,"billing_status":model.billing_status,
    });
    if let Some(rate) = model.token_price {
        row["group_ratio"] = json!(rate.group_multiplier);
        if let Some(amount) = rate.request {
            row["billing_mode"] = json!("per_request");
            row["unit"] = json!("request");
            row["request_price"] = json!(amount);
        } else if let (Some(input), Some(output)) = (rate.input, rate.output) {
            row["billing_mode"] = json!("per_token");
            row["unit"] = json!("million_tokens");
            row["input_price"] = json!(input);
            row["output_price"] = json!(output);
            row["cache_read_price"] = json!(rate.cache_read);
            row["cache_write_price"] = json!(rate.cache_write);
        } else {
            row["billing_mode"] = json!("tiered_decimal");
            row["unit"] = json!(rate.unit);
            row["constant_token_rates"] = json!(rate.constant_token_rates);
            row["cache_write_12h_tiers"] = json!(rate.cache_write_12h_tiers);
        }
    } else if let Some(upstream) = model.upstream_cost_price {
        row["billing_mode"] = json!("upstream_cost");
        row["unit"] = json!("usage.cost");
        row["upstream_cost_price"] = json!(upstream);
    } else {
        row["billing_mode"] = json!("image");
        row["unit"] = json!("image_variant");
    }
    if !model.image_variants.is_empty() {
        row["image_variants"] = json!(model.image_variants);
    }
    row
}

async fn prices(
    state: &Reads,
    secret: &str,
    peer: SocketAddr,
    query: Option<&str>,
) -> Result<Value, Error> {
    let mut tx = state.pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    let (actor, _) = state.key(&mut tx, secret, peer).await.map_err(Error::Key)?;
    let requested = selector(query)?;
    if !PricingHttp::enabled(&mut tx)
        .await
        .map_err(|_| Error::Unavailable)?
        || crate::abuse::is_marked_in_transaction(&mut tx, actor.user_id)
            .await
            .map_err(|_| Error::Unavailable)?
    {
        return Err(Error::Forbidden);
    }
    let (_, remaining, unlimited) = key_quota_snapshot(&mut tx, actor.credential_id)
        .await
        .map_err(|_| Error::Unavailable)?;
    if !unlimited && remaining <= 0 {
        return Err(Error::Key(Failure::Unauthorized));
    }
    let row = sqlx::query(
        "SELECT group_name,auto_groups,CASE WHEN model_limits_enabled THEN model_limits END AS models, \
         floor(extract(epoch FROM clock_timestamp()))::bigint AS observed_at \
         FROM core_identity.api_key_settings WHERE credential_id=$1 AND enabled"
    ).bind(actor.credential_id).fetch_one(&mut *tx).await?;
    let selected: String = row.try_get("group_name")?;
    let mut groups = routing_group_names_in_transaction(&mut tx, actor.user_id)
        .await
        .map_err(|_| Error::Unavailable)?;
    if selected == AUTOMATIC_ROUTING_SELECTION {
        let mut auto: Vec<String> = row.try_get("auto_groups")?;
        if auto.is_empty() {
            auto = crate::request_limits::global_auto_groups(&mut tx).await?;
        }
        if !auto.is_empty() {
            groups.retain(|g| auto.contains(g));
        }
    } else {
        groups.retain(|g| g == &selected);
    }
    if groups.is_empty() {
        return Err(Error::Forbidden);
    }
    let now: i64 = row.try_get("observed_at")?;
    let limits: Option<Vec<String>> = row.try_get("models")?;
    tx.commit().await?;
    let catalog = state
        .prices
        .current_surface()
        .map_err(|_| Error::Unavailable)?
        .project_key(&groups, limits.as_deref(), requested.as_deref())
        .map_err(|_| Error::Unavailable)?
        .ok_or(Error::Forbidden)?;
    let data: Vec<_> = catalog.models.into_iter().map(entry).collect();
    if requested.is_some() && data.is_empty() {
        return Err(Error::NotFound);
    }
    Ok(json!({
        "success":true,"data":data,"updated_at":now,"scope":"token",
        "pricing_schema_version":2,"pricing_currency":"USD",
        "price_basis":"configured_base_rates","final_cost_depends_on_usage":true
    }))
}

pub(super) async fn read(
    State(state): State<Reads>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
    peer: Result<ConnectInfo<SocketAddr>, ExtensionRejection>,
) -> Response {
    let secret = match bearer(&headers) {
        Ok(secret) => secret,
        Err(failure) => return failure.into_response(),
    };
    let Ok(ConnectInfo(peer)) = peer else {
        return Failure::Ip.into_response();
    };
    if headers.contains_key("x-lmm-group") {
        return Error::Invalid.into_response();
    }
    match prices(&state, secret, peer, query.as_deref()).await {
        Ok(value) => no_store(Json(value).into_response()),
        Err(error) => error.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_http::pricing::{
        PricingSurface,
        tests::{gateway, upstream_cost_gateway},
    };
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;

    #[test]
    fn token_price_selector_is_a_single_bounded_model() {
        assert_eq!(selector(None).unwrap(), None);
        assert_eq!(
            selector(Some("model=vendor%2Fmodel")).unwrap().as_deref(),
            Some("vendor/model")
        );
        for q in [
            "model=m&group=private",
            "key=other",
            "model=m&model=x",
            "model=%FF",
            "model=x%00y",
        ] {
            assert!(selector(Some(q)).is_err());
        }
        assert!(selector(Some(&format!("model={}", "a".repeat(513)))).is_err());
    }

    #[tokio::test]
    async fn token_pricing_requires_bearer_before_database_and_preserves_usage_pricing() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused@127.0.0.1:1/unused")
            .unwrap();
        let gateway = upstream_cost_gateway(pool.clone(), false);
        let app = gateway.key_read_router(pool);
        let (status, _) = call(&app, "/v1/pricing", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let surface = PricingSurface::from_gateway(&gateway).unwrap();
        let catalog = surface
            .project(
                Some(&["allowed".into()]),
                Some(&["openrouter/fusion".into()]),
            )
            .unwrap();
        let price = entry(catalog.models.into_iter().next().unwrap());
        assert_eq!(price["billing_mode"], "upstream_cost");
        assert_eq!(price["upstream_cost_price"]["cost_source"], "usage.cost");
        assert!(price.get("input_price").is_none());
        assert!(price.get("request_price").is_none());
    }

    async fn call(app: &Router, path: &str, secret: Option<&str>) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .uri(path)
            .extension(ConnectInfo("127.0.0.1:8123".parse::<SocketAddr>().unwrap()));
        if let Some(secret) = secret {
            request = request.header(header::AUTHORIZATION, format!("Bearer {secret}"));
        }
        let out = app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(out.headers()[header::CACHE_CONTROL], "no-store");
        let status = out.status();
        let data = to_bytes(out.into_body(), 64 * 1024).await.unwrap();
        (status, serde_json::from_slice(&data).unwrap())
    }

    #[sqlx::test(migrations = false)]
    async fn token_pricing_pg_respects_live_key_group_model_ip_and_site_limits(pool: PgPool) {
        crate::core_schema::init(&pool).await.unwrap();
        let identity = crate::identity::IdentityStore::from_pool(pool.clone());
        let session = identity.bootstrap_user(7, 1).await.unwrap();
        let key = identity
            .issue_key(
                &session.secret,
                crate::accounts::Account {
                    kind: crate::accounts::AccountKind::Personal,
                    id: 7,
                },
                crate::funding::FundingPolicy::new_personal_key(),
                3600,
            )
            .await
            .unwrap();
        sqlx::query("INSERT INTO core_identity.user_routing_groups(user_id,group_name,enabled,source_reference) VALUES(7,'allowed',TRUE,'pricing-test')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO core_identity.api_key_settings(credential_id,name,group_name,auto_groups,model_limits_enabled,model_limits) VALUES($1,'pricing-key','auto',ARRAY['allowed','private'],TRUE,ARRAY['model'])")
            .bind(key.id).execute(&pool).await.unwrap();
        let role = crate::test_runtime::RuntimeRole::create(&pool).await;
        role.optional("core_charging").await;
        role.optional("core_console").await;
        let app = gateway(role.pool.clone()).key_read_router(role.pool.clone());
        let token = Some(key.secret.as_str());
        let (code, body) = call(&app, "/v1/pricing", token).await;
        assert_eq!(code, StatusCode::OK, "{body}");
        assert_eq!(body["scope"], "token");
        assert_eq!(body["data"].as_array().unwrap().len(), 2);
        assert_eq!(body["data"][0]["model"], "friendly");
        assert_eq!(body["data"][1]["model"], "model");
        assert_eq!(body["data"][0]["group"], "allowed");
        assert_eq!(body["data"][0]["input_price"], json!(2.5));
        assert_eq!(body["data"][0]["output_price"], 5);
        assert!(!body.to_string().contains("provider-model"));
        assert_eq!(
            call(&app, "/v1/pricing?model=model", token).await.1["data"],
            json!([body["data"][1]])
        );
        assert_eq!(
            call(&app, "/v1/pricing?model=friendly", token).await.1["data"],
            json!([body["data"][0]])
        );
        for path in ["/v1/pricing?model=claude", "/v1/pricing?model=missing"] {
            assert_eq!(call(&app, path, token).await.0, StatusCode::NOT_FOUND);
        }
        assert_eq!(
            call(&app, "/v1/pricing?group=private", token).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            call(&app, "/v1/pricing", Some(&session.secret)).await.0,
            StatusCode::UNAUTHORIZED
        );
        sqlx::query("UPDATE core_identity.api_key_settings SET auto_groups=ARRAY['private'] WHERE credential_id=$1")
            .bind(key.id).execute(&pool).await.unwrap();
        assert_eq!(
            call(&app, "/v1/pricing", token).await.0,
            StatusCode::FORBIDDEN
        );
        sqlx::query("UPDATE core_identity.api_key_settings SET auto_groups='{}',allow_ips=ARRAY['192.0.2.1'::inet] WHERE credential_id=$1")
            .bind(key.id).execute(&pool).await.unwrap();
        assert_eq!(
            call(&app, "/v1/pricing", token).await.0,
            StatusCode::FORBIDDEN
        );
        sqlx::query(
            "UPDATE core_identity.api_key_settings SET allow_ips='{}' WHERE credential_id=$1",
        )
        .bind(key.id)
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(call(&app, "/v1/pricing", token).await.0, StatusCode::OK);
        sqlx::query(
            "UPDATE core_request_limits.auto_policy SET groups=ARRAY['private'] WHERE singleton",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            call(&app, "/v1/pricing", token).await.0,
            StatusCode::FORBIDDEN
        );
        sqlx::query(
            "UPDATE core_identity.api_key_settings SET group_name='allowed' WHERE credential_id=$1",
        )
        .bind(key.id)
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(call(&app, "/v1/pricing", token).await.0, StatusCode::OK);
        sqlx::query("INSERT INTO core_console.options(key,value) VALUES('HeaderNavModules',$1) ON CONFLICT(key) DO UPDATE SET value=EXCLUDED.value")
            .bind(r#"{"pricing":false}"#).execute(&pool).await.unwrap();
        assert_eq!(
            call(&app, "/v1/pricing", token).await.0,
            StatusCode::FORBIDDEN
        );
        sqlx::query("UPDATE core_console.options SET value=$1 WHERE key='HeaderNavModules'")
            .bind(r#"{"pricing":true}"#)
            .execute(&pool)
            .await
            .unwrap();
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO core_charging.budgets(scope,key_id,issuer_user_id,period,limit_credits,unlimited) VALUES('key',$1,7,'lifetime',0,FALSE)")
            .bind(key.id).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(
            call(&app, "/v1/pricing", token).await.0,
            StatusCode::UNAUTHORIZED
        );
        let unchanged: bool = sqlx::query_scalar("SELECT accessed_at IS NULL AND NOT EXISTS (SELECT FROM core_charging.requests) AND NOT EXISTS (SELECT FROM core_billing.ledger_entries) FROM core_identity.api_key_settings WHERE credential_id=$1")
            .bind(key.id).fetch_one(&pool).await.unwrap();
        assert!(unchanged);
        role.cleanup().await;
    }
}
