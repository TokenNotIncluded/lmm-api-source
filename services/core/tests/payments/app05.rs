use super::*;
use lmm_core::payments::discounts::{self, Definition};

async fn fixture(pool: &PgPool) -> Fixture {
    // Coupon admission also reads the real weekly owner restriction.
    lmm_core::core_schema::init(pool).await.unwrap();
    let mut f = fixture_with_initialized_schema(pool, 6).await;
    f.store = quantity_store(pool, quantity_policy(7, 1));
    f
}
fn definition() -> Definition {
    Definition {
        code: " save20 ".into(),
        name: "Platform top-up".into(),
        discount_percent: 20,
        min_credit_units: 500_000,
        max_uses: 1,
        enabled: true,
        starts_at: 0,
        ends_at: 0,
    }
}

#[sqlx::test]
async fn app05_authority_window_minimum_and_http(pool: PgPool) {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let f = fixture(&pool).await;
    let ordinary = f.identity.bootstrap_user(102, 0).await.unwrap();
    assert_eq!(
        f.store
            .save_discount(&ordinary.secret, None, definition())
            .await
            .unwrap_err(),
        Error::Denied
    );
    let code = f
        .store
        .save_discount(&f.secret, None, definition())
        .await
        .unwrap();
    assert_eq!(
        f.store
            .quote_discount(&f.secret, 5003, 100_000, "SAVE20")
            .await
            .unwrap_err(),
        Error::Denied
    );
    let mut future = definition();
    future.starts_at = 253402300700;
    f.store
        .save_discount(&f.secret, Some(code.id), future)
        .await
        .unwrap();
    assert_eq!(
        f.store
            .quote_discount(&f.secret, 5003, 1_000_000, "SAVE20")
            .await
            .unwrap_err(),
        Error::Denied
    );
    let mut expired = definition();
    expired.ends_at = 1;
    f.store
        .save_discount(&f.secret, Some(code.id), expired)
        .await
        .unwrap();
    assert_eq!(
        f.store
            .quote_discount(&f.secret, 5003, 1_000_000, "SAVE20")
            .await
            .unwrap_err(),
        Error::Denied
    );
    f.store
        .save_discount(&f.secret, Some(code.id), definition())
        .await
        .unwrap();
    let router = discounts::http::router(f.store.0.clone());
    let response = router.clone().oneshot(Request::builder().method("POST").uri("/core/v1/payment-discounts/quote")
        .header("authorization", format!("Bearer {}", f.secret)).header("content-type", "application/json")
        .body(Body::from(r#"{"payment_channel_id":5003,"credit_units":1000000,"discount_code":"SAVE20"}"#)).unwrap()).await.unwrap();
    assert_eq!(response.status(), 200);
    let value: Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(value["data"]["amount_minor"], 1109);
    let response = router.oneshot(Request::builder().method("POST").uri("/core/v1/payment-discounts/quote")
        .header("content-type", "application/json").body(Body::from(r#"{"payment_channel_id":5003,"credit_units":1000000,"discount_code":"SAVE20"}"#)).unwrap()).await.unwrap();
    assert_eq!(response.status(), 403);
}

#[sqlx::test]
async fn retired_discount_cannot_prepare_new_wallet_order(pool: PgPool) {
    let f = fixture(&pool).await;
    f.store
        .save_discount(&f.secret, None, definition())
        .await
        .unwrap();
    let mut request = pb::PreparePersonalTopupRequest {
        mutation: mutation("app05_personal_wire_01"),
        payment_channel_id: 5003,
        currency: "CNY".into(),
        amount_minor: 0,
        requested_credit_units: 1_000_000,
        discount_code: " save20 ".into(),
    };
    assert_eq!(
        f.store
            .prepare_personal(&f.secret, request.clone())
            .await
            .unwrap_err(),
        Error::Denied
    );
    request.discount_code.clear();
    let intent = f.store.prepare_personal(&f.secret, request).await.unwrap();
    assert_eq!(
        (intent.account_id, intent.credit_units),
        (f.account, 1_000_000)
    );
}
