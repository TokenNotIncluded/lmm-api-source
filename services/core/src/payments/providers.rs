//! Provider bytes are verified inside Core before durable proof admission.
//! Wire contracts follow the former monolith and the pinned official Waffo SDKs.
use hmac::KeyInit as _;
use std::collections::BTreeMap;

use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use md5::Md5;
use rsa::{Pkcs1v15Sign, PublicKey, pkcs8::DecodePublicKey, traits::PublicKeyParts};
use serde_json::Value;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use super::{
    Channel, Error, Result,
    stripe::{self, EventKind, Verified},
    valid_id,
};

fn public_key(value: &str) -> Result<PublicKey> {
    let key = if value.starts_with("-----BEGIN PUBLIC KEY-----") {
        PublicKey::from_public_key_pem(value).map_err(|_| Error::Invalid)?
    } else {
        let der = STANDARD.decode(value).map_err(|_| Error::Invalid)?;
        PublicKey::from_public_key_der(&der).map_err(|_| Error::Invalid)?
    };
    if !(2048..=8192).contains(&key.n().bit_width()) {
        return Err(Error::Invalid);
    }
    Ok(key)
}

fn https_url(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str().is_some()
            && u.username().is_empty()
            && u.password().is_none()
            && u.fragment().is_none()
    })
}

pub(super) fn valid_channel(c: &Channel) -> bool {
    let v = &c.verification;
    let shared_secret = || {
        c.webhook_secrets.iter().all(|key| {
            (16..=4096).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
        })
    };
    let no_checkout = v.payment_type.is_empty()
        && v.endpoint.is_empty()
        && v.notify_url.is_empty()
        && v.return_url.is_empty();
    if c.provider != "waffo" && v.waffo_inquiry.is_some() {
        return false;
    }
    match c.provider.as_str() {
        "stripe" => {
            c.merchant.starts_with("acct_")
                && c.currency == "USD"
                && c.credits_per_minor == 5000
                && no_checkout
                && v.store_id.is_empty()
                && v.product_id.is_empty()
                && c.webhook_secrets.iter().all(|key| {
                    key.starts_with("whsec_")
                        && (16..=256).contains(&key.len())
                        && key.bytes().all(|b| b.is_ascii_graphic())
                })
        }
        "epay" => {
            matches!(c.currency.as_str(), "CNY" | "LDC")
                && valid_id(&v.payment_type)
                && !v.payment_type.eq_ignore_ascii_case("fastpay")
                && v.store_id.is_empty()
                && v.product_id.is_empty()
                && shared_secret()
                && https_url(&v.endpoint)
                && reqwest::Url::parse(&v.endpoint).is_ok_and(|u| u.query().is_none())
                && if c.currency == "LDC" {
                    v.endpoint.trim_end_matches('/') == "https://credit.linux.do/epay"
                        && v.payment_type == "epay"
                        && v.notify_url.len() <= 100
                        && v.return_url.len() <= 100
                } else {
                    reqwest::Url::parse(&v.endpoint).is_ok_and(|u| {
                        u.host_str().is_some_and(|host| {
                            !host
                                .trim_end_matches('.')
                                .eq_ignore_ascii_case("credit.linux.do")
                        })
                    })
                }
                && https_url(&v.notify_url)
                && https_url(&v.return_url)
        }
        "creem" => {
            no_checkout
                && v.store_id.is_empty()
                && (v.product_id.is_empty() || valid_id(&v.product_id))
                && matches!(c.currency.as_str(), "USD" | "CNY" | "EUR")
                && shared_secret()
        }
        "coinbase" => {
            no_checkout
                && v.store_id.is_empty()
                && v.product_id.is_empty()
                && c.currency == "USD"
                && c.credits_per_minor == 5000
                && c.max_amount_minor <= 10_000_000_000
                && shared_secret()
        }
        "waffo" => {
            no_checkout
                && v.store_id.is_empty()
                && v.product_id.is_empty()
                && c.currency == "USD"
                // A provider-wide public key alone does not establish which
                // account received funds. Both environments require Core's
                // independent inquiry using private account credentials.
                && v.waffo_inquiry.as_ref().is_some_and(|inquiry| inquiry.allows_environment(&c.environment))
                && c.webhook_secrets.iter().all(|key| public_key(key).is_ok())
        }
        "waffo_pancake" => {
            no_checkout
                && valid_id(&v.store_id)
                && valid_id(&v.product_id)
                && matches!(c.currency.as_str(), "USD" | "CNY")
                && c.webhook_secrets.iter().all(|key| public_key(key).is_ok())
        }
        _ => false,
    }
}

use crate::hex_codec::encode as hex;

fn unhex(value: &[u8]) -> Result<Vec<u8>> {
    crate::hex_codec::decode(value).map_err(|_| Error::Invalid)
}

fn stable_key(parts: &[&str]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(format!("{}:", part.len()));
        hash.update(part.as_bytes());
    }
    format!("pay_{}", hex(hash.finalize()))
}

fn text<'a>(object: &'a Value, field: &str) -> Result<&'a str> {
    object
        .get(field)
        .and_then(Value::as_str)
        .ok_or(Error::Invalid)
}
fn id<'a>(object: &'a Value, field: &str) -> Result<&'a str> {
    let value = text(object, field)?;
    if !valid_id(value) {
        return Err(Error::Invalid);
    }
    Ok(value)
}

fn reference_id(value: &Value) -> Result<&str> {
    let value = value
        .as_str()
        .or_else(|| value.get("id").and_then(Value::as_str))
        .ok_or(Error::Invalid)?;
    if !valid_id(value) {
        return Err(Error::Invalid);
    }
    Ok(value)
}

/// Decimal protocol amounts are parsed as integers, with no float rounding.
pub(super) fn decimal_minor(value: &str) -> Result<i64> {
    if value.is_empty() || value.len() > 20 {
        return Err(Error::Invalid);
    }
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 2
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || (value.contains('.') && fraction.is_empty())
    {
        return Err(Error::Invalid);
    }
    let whole: i64 = whole.parse().map_err(|_| Error::Invalid)?;
    let fraction = match fraction.len() {
        0 => 0,
        1 => i64::from(fraction.as_bytes()[0] - b'0') * 10,
        _ => {
            i64::from(fraction.as_bytes()[0] - b'0') * 10 + i64::from(fraction.as_bytes()[1] - b'0')
        }
    };
    let amount = whole
        .checked_mul(100)
        .and_then(|n| n.checked_add(fraction))
        .ok_or(Error::Invalid)?;
    if amount <= 0 {
        return Err(Error::Invalid);
    }
    Ok(amount)
}

fn paid(event_id: String, transaction: String, amount_minor: i64) -> Verified {
    Verified {
        event_id,
        transaction,
        kind: EventKind::Credit,
        amount_minor,
        refund_id: None,
        hold_receipt_id: None,
        dispatch_key: None,
    }
}

pub(super) fn rsa_verify(keys: &[String], bytes: &[u8], signature: &[u8]) -> Result<()> {
    let signature = STANDARD.decode(signature).map_err(|_| Error::Denied)?;
    let digest = Sha256::digest(bytes);
    if keys.iter().any(|key| {
        public_key(key).is_ok_and(|key| {
            key.verify(Pkcs1v15Sign::new::<Sha256>(), &digest, &signature)
                .is_ok()
        })
    }) {
        Ok(())
    } else {
        Err(Error::Denied)
    }
}

pub(super) fn verify(
    payload: &[u8],
    signature: &[u8],
    channel: &Channel,
    intent_id: i64,
    currency: &str,
    amount: i64,
    now: i64,
) -> Result<Verified> {
    if channel.provider == "stripe" {
        return stripe::verify(
            payload, signature, channel, intent_id, currency, amount, now,
        );
    }
    if payload.is_empty()
        || payload.len() > 32 * 1024
        || signature.is_empty()
        || signature.len() > 2048
        || intent_id <= 0
        || amount <= 0
    {
        return Err(Error::Invalid);
    }
    if !channel.validate() {
        return Err(Error::Unavailable);
    }
    if currency != channel.currency || amount > channel.max_amount_minor {
        return Err(Error::Conflict);
    }
    let order = format!("top_{intent_id}");
    match channel.provider.as_str() {
        "epay" => verify_epay(payload, signature, channel, &order, amount),
        "creem" => verify_creem(payload, signature, channel, &order, amount),
        "coinbase" => verify_coinbase(payload, signature, channel, &order, amount, now),
        "waffo" => verify_waffo(payload, signature, channel, &order, amount),
        "waffo_pancake" => verify_pancake(payload, signature, channel, &order, amount, now),
        _ => Err(Error::Unavailable),
    }
}

fn epay_signature(values: &BTreeMap<String, String>, secret: &str) -> String {
    let input = Zeroizing::new(
        values
            .iter()
            .filter(|(key, value)| {
                key.as_str() != "sign" && key.as_str() != "sign_type" && !value.is_empty()
            })
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join("&")
            + secret,
    );
    hex(Md5::digest(input.as_bytes()))
}

pub(super) fn epay_checkout(channel: &Channel, order: &str, amount: i64) -> Result<String> {
    epay_checkout_named(channel, order, amount, "Account top-up")
}

pub(super) fn epay_checkout_named(
    channel: &Channel,
    order: &str,
    amount: i64,
    label: &str,
) -> Result<String> {
    if channel.provider != "epay"
        || !channel.validate()
        || !valid_id(order)
        || amount <= 0
        || amount > channel.max_amount_minor
    {
        return Err(Error::Invalid);
    }
    let v = &channel.verification;
    let mut fields = BTreeMap::from([
        ("pid".to_owned(), channel.merchant.clone()),
        ("type".to_owned(), v.payment_type.clone()),
        ("out_trade_no".to_owned(), order.to_owned()),
        ("notify_url".to_owned(), v.notify_url.clone()),
        ("return_url".to_owned(), v.return_url.clone()),
        ("name".to_owned(), label.to_owned()),
        (
            "money".to_owned(),
            format!("{}.{:02}", amount / 100, amount % 100),
        ),
        ("sign_type".to_owned(), "MD5".to_owned()),
    ]);
    fields.insert(
        "sign".to_owned(),
        epay_signature(&fields, &channel.webhook_secrets[0]),
    );
    let query = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(&fields)
        .finish();
    let path = if channel.currency == "LDC" {
        "/pay/submit.php"
    } else {
        "/submit.php"
    };
    Ok(format!(
        "{}{path}?{query}",
        v.endpoint.trim_end_matches('/')
    ))
}

pub(super) fn verify_epay(
    payload: &[u8],
    signature: &[u8],
    c: &Channel,
    order: &str,
    amount: i64,
) -> Result<Verified> {
    std::str::from_utf8(payload).map_err(|_| Error::Invalid)?;
    let mut fields = BTreeMap::new();
    for (key, value) in form_urlencoded::parse(payload) {
        if !valid_id(&key)
            || value.contains(['&', '\r', '\n', '\u{fffd}'])
            || fields
                .insert(key.into_owned(), value.into_owned())
                .is_some()
        {
            return Err(Error::Invalid);
        }
    }
    if fields.len() > 32 {
        return Err(Error::Invalid);
    }
    let field = |name: &str| fields.get(name).map(String::as_str).ok_or(Error::Invalid);
    let signature_type_valid = fields
        .get("sign_type")
        .map_or(c.currency == "LDC", |value| value == "MD5");
    if !signature_type_valid
        || field("pid")? != c.merchant
        || field("type")? != c.verification.payment_type
        || field("out_trade_no")? != order
        || field("trade_status")? != "TRADE_SUCCESS"
    {
        return Err(Error::Denied);
    }
    let received = unhex(signature)?;
    if unhex(field("sign")?.as_bytes())? != received || received.len() != 16 {
        return Err(Error::Denied);
    }
    let signed = c.webhook_secrets.iter().any(|key| {
        unhex(epay_signature(&fields, key).as_bytes())
            .is_ok_and(|expected| bool::from(expected.ct_eq(&received)))
    });
    if !signed {
        return Err(Error::Denied);
    }
    if decimal_minor(field("money")?)? != amount {
        return Err(Error::Conflict);
    }
    let transaction = field("trade_no")?;
    if !valid_id(transaction) {
        return Err(Error::Invalid);
    }
    Ok(paid(
        stable_key(&[transaction, "TRADE_SUCCESS"]),
        transaction.to_owned(),
        amount,
    ))
}

fn verify_creem(
    payload: &[u8],
    signature: &[u8],
    c: &Channel,
    order: &str,
    amount: i64,
) -> Result<Verified> {
    let signature = unhex(signature)?;
    let valid = c.webhook_secrets.iter().any(|secret| {
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
            return false;
        };
        mac.update(payload);
        mac.verify_slice(&signature).is_ok()
    });
    if !valid {
        return Err(Error::Denied);
    }
    let event = stripe::unique_json(payload)?;
    let object = event.get("object").ok_or(Error::Invalid)?;
    let payment = object.get("order").ok_or(Error::Invalid)?;
    let mode = if c.environment == "live" {
        "prod"
    } else {
        "test"
    };
    if text(&event, "eventType")? != "checkout.completed"
        || text(object, "object")? != "checkout"
        || text(object, "status")? != "completed"
        || text(object, "request_id")? != order
        || text(object, "mode")? != mode
        || text(payment, "status")? != "paid"
        || text(payment, "mode")? != mode
        || payment
            .get("type")
            .is_some_and(|v| v.as_str() != Some("onetime"))
        || text(payment, "currency")?.to_uppercase() != c.currency
        || payment.get("amount_paid").and_then(Value::as_i64) != Some(amount)
        || reference_id(object.get("product").ok_or(Error::Invalid)?)? != c.verification.product_id
        || payment
            .get("product")
            .is_some_and(|v| reference_id(v).ok() != Some(&c.verification.product_id))
        || object
            .get("metadata")
            .and_then(|v| v.get("lmm_merchant"))
            .and_then(Value::as_str)
            != Some(&c.merchant)
    {
        return Err(Error::Conflict);
    }
    for nested in [payment, object.get("product").unwrap_or(&Value::Null)] {
        if nested.get("mode").is_some_and(|v| v.as_str() != Some(mode)) {
            return Err(Error::Conflict);
        }
    }
    Ok(paid(
        id(&event, "id")?.to_owned(),
        id(payment, "transaction")?.to_owned(),
        amount,
    ))
}

// Coinbase's recommended v0 authenticates the raw body and timestamp; v1 also
// includes HTTP headers, which are not payment authority in this integration.
// https://docs.cdp.coinbase.com/webhooks/verify-signatures
fn verify_coinbase(
    payload: &[u8],
    signature: &[u8],
    c: &Channel,
    order: &str,
    amount: i64,
    now: i64,
) -> Result<Verified> {
    let header = std::str::from_utf8(signature).map_err(|_| Error::Invalid)?;
    let mut fields = BTreeMap::new();
    for field in header.split(',') {
        let (key, value) = field.trim().split_once('=').ok_or(Error::Invalid)?;
        if !matches!(key, "t" | "v0" | "h" | "v1") || fields.insert(key, value).is_some() {
            return Err(Error::Invalid);
        }
    }
    let timestamp = *fields.get("t").ok_or(Error::Invalid)?;
    if timestamp.is_empty() || !timestamp.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Invalid);
    }
    let seconds: i64 = timestamp.parse().map_err(|_| Error::Invalid)?;
    if seconds <= 0 || seconds.abs_diff(now) > 300 {
        return Err(Error::Denied);
    }
    let signature = unhex(fields.get("v0").ok_or(Error::Invalid)?.as_bytes())?;
    let valid = c.webhook_secrets.iter().any(|secret| {
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
            return false;
        };
        mac.update(timestamp.as_bytes());
        mac.update(b".");
        mac.update(payload);
        mac.verify_slice(&signature).is_ok()
    });
    if !valid {
        return Err(Error::Denied);
    }
    let event = stripe::unique_json(payload)?;
    let metadata = event.get("metadata").ok_or(Error::Invalid)?;
    let event_type = "checkout.payment.success";
    if text(&event, "eventType")? != event_type
        || text(&event, "status")? != "COMPLETED"
        || text(&event, "currency")? != "USDC"
        || decimal_minor(text(&event, "amount")?)? != amount
        || text(metadata, "lmm_order_id")? != order
        || text(metadata, "lmm_core_intent_id")? != order.trim_start_matches("top_")
        || text(metadata, "lmm_merchant")? != c.merchant
        || text(metadata, "lmm_environment")? != c.environment
    {
        return Err(Error::Conflict);
    }
    let transaction = id(&event, "id")?;
    Ok(paid(
        stable_key(&[transaction, event_type]),
        transaction.to_owned(),
        amount,
    ))
}

fn verify_waffo(
    payload: &[u8],
    signature: &[u8],
    c: &Channel,
    order: &str,
    amount: i64,
) -> Result<Verified> {
    rsa_verify(&c.webhook_secrets, payload, signature)?;
    let event = stripe::unique_json(payload)?;
    let result = event.get("result").ok_or(Error::Invalid)?;
    if text(&event, "eventType")? == "REFUND_NOTIFICATION" {
        return waffo_refund(result, c, order, amount);
    }
    if text(&event, "eventType")? != "PAYMENT_NOTIFICATION"
        || text(result, "orderStatus")? != "PAY_SUCCESS"
        || text(result, "merchantOrderId")? != order
        || text(result, "paymentRequestId")? != order
        || text(result, "orderCurrency")? != c.currency
        || decimal_minor(text(result, "orderAmount")?)? != amount
        || result
            .get("merchantInfo")
            .and_then(|v| v.get("merchantId"))
            .and_then(Value::as_str)
            != Some(&c.merchant)
    {
        return Err(Error::Conflict);
    }
    let transaction = id(result, "acquiringOrderId")?;
    Ok(paid(
        stable_key(&[transaction, "PAYMENT_NOTIFICATION", "PAY_SUCCESS"]),
        transaction.to_owned(),
        amount,
    ))
}

// Global refunds carry their own immutable merchant request ID. The same
// fields are checked again against Core's authenticated refund inquiry before
// proof admission, since the RSA verification key is shared by merchants.
pub(super) fn waffo_refund(
    result: &Value,
    channel: &Channel,
    order: &str,
    original_amount: i64,
) -> Result<Verified> {
    let status = text(result, "refundStatus")?;
    let kind = match status {
        "REFUND_IN_PROGRESS" => EventKind::RefundPending,
        "ORDER_PARTIALLY_REFUNDED" | "ORDER_FULLY_REFUNDED" => EventKind::RefundSucceeded,
        "ORDER_REFUND_FAILED" => EventKind::RefundFailed,
        _ => return Err(Error::Invalid),
    };
    let amount = decimal_minor(text(result, "refundAmount")?)?;
    if amount > original_amount
        || text(result, "origPaymentRequestId")? != order
        || text(result, "userCurrency")? != channel.currency
    {
        return Err(Error::Conflict);
    }
    let request = id(result, "refundRequestId")?;
    let refund = id(result, "acquiringRefundOrderId")?;
    let transaction = id(result, "acquiringOrderId")?;
    let extra = result
        .get("extendInfo")
        .filter(|v| !v.is_null())
        .map_or(Ok(""), |v| v.as_str().ok_or(Error::Invalid))?;
    let mut hold_receipt_id = None;
    // Other merchants' opaque external metadata is not a local hold binding.
    // Only the complete LMM reference pair may identify a Core reservation.
    if let Ok(metadata) = stripe::unique_json(extra.as_bytes())
        && (metadata.get("lmm_hold_receipt_id").is_some()
            || metadata.get("lmm_refund_id").is_some())
    {
        let hold = id(&metadata, "lmm_hold_receipt_id")?;
        let local_refund = id(&metadata, "lmm_refund_id")?;
        if local_refund.len() < 16
            || text(result, "merchantRefundOrderId")? != local_refund
            || stable_key(&["submit", local_refund]) != request
        {
            return Err(Error::Conflict);
        }
        hold_receipt_id = Some(hold.to_owned());
    }
    Ok(Verified {
        event_id: stable_key(&[refund, "REFUND_NOTIFICATION", status]),
        transaction: transaction.to_owned(),
        kind,
        amount_minor: amount,
        refund_id: Some(refund.to_owned()),
        hold_receipt_id,
        dispatch_key: Some(request.to_owned()),
    })
}

fn verify_pancake(
    payload: &[u8],
    signature: &[u8],
    c: &Channel,
    order: &str,
    amount: i64,
    now: i64,
) -> Result<Verified> {
    let event = pancake_envelope(payload, signature, c, now)?;
    verify_pancake_order(&event, c, order, amount)
}

pub(super) fn pancake_envelope(
    payload: &[u8],
    signature: &[u8],
    c: &Channel,
    now: i64,
) -> Result<Value> {
    if payload.is_empty()
        || payload.len() > 32 * 1024
        || signature.is_empty()
        || signature.len() > 2048
    {
        return Err(Error::Invalid);
    }
    let header = std::str::from_utf8(signature).map_err(|_| Error::Invalid)?;
    let mut fields = BTreeMap::new();
    for field in header.split(',') {
        let (key, value) = field.trim().split_once('=').ok_or(Error::Invalid)?;
        if !matches!(key, "t" | "v1") || fields.insert(key, value).is_some() {
            return Err(Error::Invalid);
        }
    }
    let timestamp = *fields.get("t").ok_or(Error::Invalid)?;
    let timestamp_number: i64 = timestamp.parse().map_err(|_| Error::Invalid)?;
    let age = now
        .checked_mul(1000)
        .and_then(|n| n.checked_sub(timestamp_number))
        .ok_or(Error::Invalid)?;
    if !(-60_000..=45 * 60 * 1000).contains(&age) {
        return Err(Error::Denied);
    }
    let mut signed = Vec::with_capacity(timestamp.len() + 1 + payload.len());
    signed.extend_from_slice(timestamp.as_bytes());
    signed.push(b'.');
    signed.extend_from_slice(payload);
    rsa_verify(
        &c.webhook_secrets,
        &signed,
        fields.get("v1").ok_or(Error::Invalid)?.as_bytes(),
    )?;
    stripe::unique_json(payload)
}

fn verify_pancake_order(event: &Value, c: &Channel, order: &str, amount: i64) -> Result<Verified> {
    let data = event.get("data").ok_or(Error::Invalid)?;
    if matches!(
        text(event, "eventType")?,
        "refund.succeeded" | "refund.failed"
    ) {
        return verify_pancake_refund(event, c, order, amount);
    }
    let mode = if c.environment == "live" {
        "prod"
    } else {
        "test"
    };
    // "amount" falls back to a list price if the channel omitted
    // chargedAmount. Keep the pre-snapshot legacy format only.
    if (data.get("listPrice").is_some_and(|v| !v.is_null())
        || data.get("chargedAmount").is_some()
        || data.get("paymentTimestamp").is_some_and(|v| !v.is_null()))
        && data.get("chargedAmount").is_none_or(Value::is_null)
    {
        return Err(Error::Invalid);
    }
    let charged = data
        .get("chargedAmount")
        .filter(|v| !v.is_null())
        .map_or_else(
            || text(data, "amount"),
            |v| v.as_str().ok_or(Error::Invalid),
        )?;
    if text(event, "eventType")? != "order.completed"
        || text(event, "mode")? != mode
        || text(event, "storeId")? != c.verification.store_id
        || text(data, "orderMerchantExternalId")? != order
        || text(data, "currency")? != c.currency
        || decimal_minor(charged)? != amount
        || data
            .get("amount")
            .filter(|v| !v.is_null())
            .is_some_and(|v| v.as_str().and_then(|s| decimal_minor(s).ok()) != Some(amount))
        || data
            .get("orderStatus")
            .filter(|v| !v.is_null())
            .is_some_and(|v| v.as_str() != Some("completed"))
        || data
            .get("paymentStatus")
            .filter(|v| !v.is_null())
            .is_some_and(|v| v.as_str() != Some("succeeded"))
        || data
            .get("orderMetadata")
            .and_then(|v| v.get("lmm_product_id"))
            .and_then(Value::as_str)
            != Some(&c.verification.product_id)
        || data
            .get("orderMetadata")
            .and_then(|v| v.get("lmm_merchant"))
            .and_then(Value::as_str)
            != Some(&c.merchant)
    {
        return Err(Error::Conflict);
    }
    Ok(paid(
        id(event, "id")?.to_owned(),
        id(data, "paymentId")?.to_owned(),
        amount,
    ))
}

fn verify_pancake_refund(
    event: &Value,
    c: &Channel,
    order: &str,
    original: i64,
) -> Result<Verified> {
    let data = event.get("data").ok_or(Error::Invalid)?;
    let (status, kind) = match text(event, "eventType")? {
        "refund.succeeded" => ("succeeded", EventKind::RefundSucceeded),
        "refund.failed" => ("failed", EventKind::RefundFailed),
        _ => return Err(Error::Invalid),
    };
    let mode = if c.environment == "live" {
        "prod"
    } else {
        "test"
    };
    // RefundedAmount is channel evidence; Amount/OriginalPayment.Total may
    // describe a requested amount or a price snapshot and cannot replace it.
    let amount = decimal_minor(text(data, "refundedAmount")?)?;
    if text(event, "mode")? != mode
        || text(event, "storeId")? != c.verification.store_id
        || text(data, "orderMerchantExternalId")? != order
        || text(data, "currency")? != c.currency
        || text(data, "refundStatus")? != status
        || decimal_minor(text(data, "originalChargedAmount")?)? != original
        || amount > original
        || data
            .get("paymentStatus")
            .filter(|v| !v.is_null())
            .is_some_and(|v| v.as_str() != Some("succeeded"))
        || data
            .get("orderMetadata")
            .and_then(|v| v.get("lmm_product_id"))
            .and_then(Value::as_str)
            != Some(&c.verification.product_id)
        || data
            .get("orderMetadata")
            .and_then(|v| v.get("lmm_merchant"))
            .and_then(Value::as_str)
            != Some(&c.merchant)
    {
        return Err(Error::Conflict);
    }
    // The fixed predecessor's waffoPancakeRefundEventID uses EventID for
    // financial deduplication; the envelope ID only deduplicates delivery.
    // External ticket references never grant authority over a local hold.
    Ok(Verified {
        event_id: id(event, "id")?.to_owned(),
        transaction: id(data, "paymentId")?.to_owned(),
        kind,
        amount_minor: amount,
        refund_id: Some(id(event, "eventId")?.to_owned()),
        hold_receipt_id: None,
        dispatch_key: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payments::{PaymentsStore, ProviderVerification};
    use rand::{SeedableRng, rngs::StdRng};
    use rsa::{
        PrivateKey,
        pkcs8::{EncodePrivateKey, EncodePublicKey},
    };
    use serde_json::json;
    use std::sync::OnceLock;

    const NOW: i64 = 1_900_000_000;
    const SECRET: &str = "core_only_epay_secret_for_fixture";

    fn rsa_key() -> &'static PrivateKey {
        static KEY: OnceLock<PrivateKey> = OnceLock::new();
        KEY.get_or_init(|| PrivateKey::new(&mut StdRng::seed_from_u64(42), 2048).unwrap())
    }

    fn channel(provider: &str) -> Channel {
        let mut c = Channel {
            id: 7,
            provider: provider.into(),
            merchant: "merchant_fixture".into(),
            environment: "test".into(),
            currency: "USD".into(),
            webhook_secrets: vec![SECRET.into()],
            credits_per_minor: 5000,
            credit_quote: None,
            max_amount_minor: 10000,
            verification: ProviderVerification::default(),
        };
        match provider {
            "epay" => {
                c.merchant = "123".into();
                c.currency = "CNY".into();
                c.verification.payment_type = "alipay".into();
                c.verification.endpoint = "https://pay.example.test".into();
                c.verification.notify_url = "https://lmm.example.test/callbacks/7".into();
                c.verification.return_url = "https://lmm.example.test/wallet".into();
            }
            "creem" => {
                c.verification.product_id = "prod_fixture".into();
            }
            "waffo" | "waffo_pancake" => {
                c.webhook_secrets = vec![
                    rsa_key()
                        .to_public_key()
                        .to_public_key_pem(Default::default())
                        .unwrap(),
                ];
                if provider == "waffo_pancake" {
                    c.verification.store_id = "STO_fixture".into();
                    c.verification.product_id = "PROD_fixture".into();
                } else {
                    c.verification.waffo_inquiry = Some(std::sync::Arc::new(
                        crate::payments::waffo::Inquiry::new(
                            "core_only_inquiry_fixture".into(),
                            rsa_key()
                                .to_pkcs8_pem(Default::default())
                                .unwrap()
                                .to_string(),
                        )
                        .unwrap(),
                    ));
                }
            }
            _ => {}
        }
        c
    }

    fn signed_rsa(bytes: &[u8]) -> String {
        STANDARD.encode(
            rsa_key()
                .sign(Pkcs1v15Sign::new::<Sha256>(), &Sha256::digest(bytes))
                .unwrap(),
        )
    }

    fn creem_event() -> Value {
        json!({"id":"evt_creem_fixture", "eventType":"checkout.completed", "object":{
            "object":"checkout", "status":"completed", "request_id":"top_42", "mode":"test", "product":{"id":"prod_fixture"}, "metadata":{"lmm_merchant":"merchant_fixture"},
            "order":{"status":"paid", "type":"onetime", "mode":"test", "product":"prod_fixture",
                "currency":"USD", "amount_paid":100, "transaction":"tran_fixture"}}})
    }
    fn signed_creem(value: &Value) -> (Vec<u8>, String) {
        let bytes = serde_json::to_vec(value).unwrap();
        let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
        mac.update(&bytes);
        let signature = hex(mac.finalize().into_bytes());
        (bytes, signature)
    }

    fn coinbase_event() -> Value {
        json!({"id":"69163c762331ed43dc64a6ef", "eventType":"checkout.payment.success",
            "status":"COMPLETED", "amount":"1.00", "currency":"USDC",
            "metadata":{"lmm_order_id":"top_42", "lmm_core_intent_id":"42",
                "lmm_merchant":"merchant_fixture", "lmm_environment":"test"}})
    }

    fn signed_coinbase(raw: &[u8], timestamp: i64) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
        mac.update(format!("{timestamp}.").as_bytes());
        mac.update(raw);
        format!("t={timestamp},v0={}", hex(mac.finalize().into_bytes()))
    }

    #[test]
    fn coinbase_accepts_independent_golden_signature_and_binds_signed_fields() {
        let raw = br#"{"id":"69163c762331ed43dc64a6ef","eventType":"checkout.payment.success","status":"COMPLETED","amount":"1.00","currency":"USDC","metadata":{"lmm_order_id":"top_42","lmm_core_intent_id":"42","lmm_merchant":"merchant_fixture","lmm_environment":"test"}}"#;
        // Produced independently with Python hmac/hashlib, not the verifier.
        let signature = "t=1900000000,v0=4c5c5bf802d9c05b618ea3c9a0940b9921219f1fe4437a6f5103b9b7183b6b23,h=content-type x-event-id,v1=unused";
        let c = channel("coinbase");
        let proof = verify(raw, signature.as_bytes(), &c, 42, "USD", 100, NOW).unwrap();
        assert_eq!(proof.transaction, "69163c762331ed43dc64a6ef");
        assert_eq!(
            proof.event_id,
            stable_key(&["69163c762331ed43dc64a6ef", "checkout.payment.success"])
        );
        for (field, value) in [
            ("amount", "0.99"),
            ("amount", "1.001"),
            ("currency", "USD"),
            ("status", "ACTIVE"),
            ("eventType", "checkout.payment.failed"),
            ("eventType", "checkout.refund.success"),
        ] {
            let mut event = coinbase_event();
            event[field] = json!(value);
            let bytes = serde_json::to_vec(&event).unwrap();
            assert!(
                verify(
                    &bytes,
                    signed_coinbase(&bytes, NOW).as_bytes(),
                    &c,
                    42,
                    "USD",
                    100,
                    NOW
                )
                .is_err()
            );
        }
        for field in [
            "lmm_order_id",
            "lmm_core_intent_id",
            "lmm_merchant",
            "lmm_environment",
        ] {
            let mut event = coinbase_event();
            event["metadata"][field] = json!("wrong");
            let bytes = serde_json::to_vec(&event).unwrap();
            assert!(
                verify(
                    &bytes,
                    signed_coinbase(&bytes, NOW).as_bytes(),
                    &c,
                    42,
                    "USD",
                    100,
                    NOW
                )
                .is_err()
            );
        }
        let mut changed = raw.to_vec();
        changed.push(b' ');
        assert!(verify(&changed, signature.as_bytes(), &c, 42, "USD", 100, NOW).is_err());
        let duplicate = String::from_utf8(raw.to_vec())
            .unwrap()
            .replacen("{", "{\"amount\":\"1.00\",", 1)
            .into_bytes();
        assert!(
            verify(
                &duplicate,
                signed_coinbase(&duplicate, NOW).as_bytes(),
                &c,
                42,
                "USD",
                100,
                NOW
            )
            .is_err()
        );
    }

    #[test]
    fn coinbase_rejects_missing_v0_duplicate_fields_and_expired_or_future_timestamps() {
        let c = channel("coinbase");
        let bytes = serde_json::to_vec(&coinbase_event()).unwrap();
        for delta in [-301, 301] {
            assert!(
                verify(
                    &bytes,
                    signed_coinbase(&bytes, NOW + delta).as_bytes(),
                    &c,
                    42,
                    "USD",
                    100,
                    NOW
                )
                .is_err()
            );
        }
        for delta in [-300, 300] {
            assert!(
                verify(
                    &bytes,
                    signed_coinbase(&bytes, NOW + delta).as_bytes(),
                    &c,
                    42,
                    "USD",
                    100,
                    NOW
                )
                .is_ok()
            );
        }
        let good = signed_coinbase(&bytes, NOW);
        for bad in [
            format!("{good},t={NOW}"),
            format!("{good},v0=00"),
            good.replace("v0=", "v1="),
            good.replace("t=1900000000", "t=1900000000junk"),
        ] {
            assert!(verify(&bytes, bad.as_bytes(), &c, 42, "USD", 100, NOW).is_err());
        }
    }

    #[tokio::test]
    async fn coinbase_requires_dedicated_environment_secret_and_exact_usd_policy() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgresql://synthetic:synthetic@127.0.0.1:1/synthetic")
            .unwrap();
        let a = channel("coinbase");
        let mut b = a.clone();
        b.id = 8;
        b.environment = "live".into();
        assert!(PaymentsStore::new(pool.clone(), vec![a.clone(), b.clone()]).is_err());
        b.webhook_secrets = vec!["independent_live_coinbase_secret".into()];
        assert!(PaymentsStore::new(pool, vec![a.clone(), b]).is_ok());
        for case in 0..3 {
            let mut invalid = a.clone();
            match case {
                0 => invalid.currency = "CNY".into(),
                1 => invalid.credits_per_minor = 1,
                _ => invalid.max_amount_minor = 10_000_000_001,
            }
            assert!(!invalid.validate());
        }
    }

    #[test]
    fn epay_accepts_legacy_golden_signature_and_rejects_field_changes() {
        // Golden MD5 produced independently with Python hashlib for the former Go protocol.
        let signature = "89203adb25927f2c37b912f9a81ce712";
        let raw = format!(
            "pid=123&type=alipay&out_trade_no=top_42&trade_no=trade_fixture&money=1.00&trade_status=TRADE_SUCCESS&sign_type=MD5&sign={signature}"
        );
        let c = channel("epay");
        let proof = verify(
            raw.as_bytes(),
            signature.as_bytes(),
            &c,
            42,
            "CNY",
            100,
            NOW,
        )
        .unwrap();
        assert_eq!(proof.transaction, "trade_fixture");
        assert_eq!(
            proof.event_id,
            stable_key(&["trade_fixture", "TRADE_SUCCESS"])
        );
        for changed in [
            raw.replace("money=1.00", "money=1.01"),
            raw.replace("pid=123", "pid=456"),
            format!("{raw}&money=1.00"),
            raw.replace("top_42", "top_43"),
        ] {
            assert!(
                verify(
                    changed.as_bytes(),
                    signature.as_bytes(),
                    &c,
                    42,
                    "CNY",
                    100,
                    NOW
                )
                .is_err()
            );
        }
        let mut ldc = c.clone();
        ldc.currency = "LDC".into();
        assert!(!ldc.validate());
        ldc.verification.endpoint = "https://credit.linux.do/epay".into();
        ldc.verification.payment_type = "epay".into();
        let ldc_signature = "e4aceb080967f2a788b8cc31ff3e6231";
        let ldc_raw = raw
            .replace("type=alipay", "type=epay")
            .replace(signature, ldc_signature)
            .replace("&sign_type=MD5", "");
        assert!(
            verify(
                ldc_raw.as_bytes(),
                ldc_signature.as_bytes(),
                &ldc,
                42,
                "LDC",
                100,
                NOW
            )
            .is_ok()
        );
        assert!(
            verify(
                format!("{ldc_raw}&sign_type=SHA256").as_bytes(),
                ldc_signature.as_bytes(),
                &ldc,
                42,
                "LDC",
                100,
                NOW
            )
            .is_err()
        );
        ldc.currency = "CNY".into();
        assert!(!ldc.validate());
    }

    #[test]
    fn epay_checkout_signs_only_core_owned_fields() {
        let c = channel("epay");
        for endpoint in [
            "https://credit.linux.do/epay",
            "https://CREDIT.LINUX.DO/epay",
            "https://credit.linux.do./epay",
            "https://CREDIT.LINUX.DO./epay",
        ] {
            let mut cash = c.clone();
            cash.verification.endpoint = endpoint.into();
            assert!(
                !cash.validate(),
                "CNY accepted Linux DO endpoint: {endpoint}"
            );
            assert!(epay_checkout(&cash, "top_42", 100).is_err());
        }
        let url = epay_checkout(&c, "top_42", 100).unwrap();
        let parsed = reqwest::Url::parse(&url).unwrap();
        let query: BTreeMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(parsed.path(), "/submit.php");
        assert_eq!(query.get("money").unwrap(), "1.00");
        assert_eq!(query.get("out_trade_no").unwrap(), "top_42");
        assert_eq!(query.get("pid").unwrap(), "123");
        assert_eq!(query.get("notify_url").unwrap(), &c.verification.notify_url);
        assert!(!query.contains_key("trade_status"));
        assert!(!url.contains(SECRET));
        let mut ldc = c;
        ldc.currency = "LDC".into();
        ldc.verification.payment_type = "epay".into();
        ldc.verification.endpoint = "https://credit.linux.do/epay".into();
        let url = reqwest::Url::parse(&epay_checkout(&ldc, "top_42", 100).unwrap()).unwrap();
        assert_eq!(url.path(), "/epay/pay/submit.php");
        assert_eq!(
            url.query_pairs().find(|(key, _)| key == "type").unwrap().1,
            "epay"
        );
        ldc.verification.return_url = format!("https://lmm.example.test/{}", "x".repeat(100));
        assert!(!ldc.validate());
    }

    #[test]
    fn creem_requires_signature_paid_amount_product_and_mode() {
        let c = channel("creem");
        let mut unsupported_currency = c.clone();
        unsupported_currency.currency = "JPY".into();
        assert!(!unsupported_currency.validate());
        let original = creem_event();
        let (raw, signature) = signed_creem(&original);
        assert!(verify(&raw, signature.as_bytes(), &c, 42, "USD", 100, NOW).is_ok());
        assert!(verify(&raw, b"00", &c, 42, "USD", 100, NOW).is_err());
        for path in ["amount_paid", "product", "status"] {
            let mut changed = original.clone();
            changed["object"]["order"][path] = if path == "amount_paid" {
                json!(99)
            } else {
                json!("wrong")
            };
            let (raw, signature) = signed_creem(&changed);
            assert!(verify(&raw, signature.as_bytes(), &c, 42, "USD", 100, NOW).is_err());
        }
        let mut live = c;
        live.environment = "live".into();
        assert!(verify(&raw, signature.as_bytes(), &live, 42, "USD", 100, NOW).is_err());
    }

    #[test]
    fn waffo_rsa_proof_binds_merchant_order_currency_and_amount() {
        let c = channel("waffo");
        let event = json!({"eventType":"PAYMENT_NOTIFICATION", "result":{
            "merchantOrderId":"top_42", "paymentRequestId":"top_42", "acquiringOrderId":"acq_fixture",
            "orderStatus":"PAY_SUCCESS", "orderCurrency":"USD", "orderAmount":"1.00",
            "merchantInfo":{"merchantId":"merchant_fixture"}}});
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_rsa(&raw);
        assert!(verify(&raw, signature.as_bytes(), &c, 42, "USD", 100, NOW).is_ok());
        let mut changed = event;
        changed["result"]["merchantInfo"]["merchantId"] = json!("different_merchant");
        let changed = serde_json::to_vec(&changed).unwrap();
        assert!(
            verify(
                &changed,
                signed_rsa(&changed).as_bytes(),
                &c,
                42,
                "USD",
                100,
                NOW
            )
            .is_err()
        );
        assert!(verify(&raw, signature.as_bytes(), &c, 43, "USD", 100, NOW).is_err());
        assert!(verify(&raw, signature.as_bytes(), &c, 42, "USD", 101, NOW).is_err());
    }

    fn pancake_event() -> Value {
        json!({"id":"delivery_fixture", "eventId":"payment_fixture", "eventType":"order.completed",
            "mode":"test", "storeId":"STO_fixture", "data":{
                "orderMerchantExternalId":"top_42", "orderId":"ORD_fixture", "paymentId":"PAY_fixture", "orderStatus":"completed",
                "paymentStatus":"succeeded", "chargedAmount":"1.00", "amount":"1.00", "currency":"USD",
                "orderMetadata":{"lmm_product_id":"PROD_fixture", "lmm_merchant":"merchant_fixture"}}})
    }
    fn signed_pancake(raw: &[u8], timestamp: i64) -> String {
        let mut signed = format!("{timestamp}.").into_bytes();
        signed.extend_from_slice(raw);
        format!("t={timestamp},v1={}", signed_rsa(&signed))
    }

    #[test]
    fn pancake_external_refund_signed_identity_and_amount_binding() {
        let c = channel("waffo_pancake");
        let mut event = pancake_event();
        event["eventType"] = json!("refund.succeeded");
        event["eventId"] = json!("REF_business");
        event["data"]["refundStatus"] = json!("succeeded");
        event["data"]["refundedAmount"] = json!("0.40");
        event["data"]["originalChargedAmount"] = json!("1.00");
        event["data"]["refundTicketMerchantExternalId"] = json!("untrusted_local_hold");
        let check = |value: &Value| {
            let raw = serde_json::to_vec(value).unwrap();
            let signature = signed_pancake(&raw, NOW * 1000);
            verify(&raw, signature.as_bytes(), &c, 42, "USD", 100, NOW)
        };
        let verified = check(&event).unwrap();
        assert_eq!(verified.kind, EventKind::RefundSucceeded);
        assert_eq!(verified.amount_minor, 40);
        assert_eq!(verified.event_id, "delivery_fixture");
        assert_eq!(verified.refund_id.as_deref(), Some("REF_business"));
        assert_eq!(verified.transaction, "PAY_fixture");
        assert!(verified.hold_receipt_id.is_none());
        assert!(verified.dispatch_key.is_none());
        let mut retry = event.clone();
        retry["id"] = json!("delivery_second");
        assert_eq!(check(&retry).unwrap().refund_id, verified.refund_id);
        event["eventType"] = json!("refund.failed");
        event["data"]["refundStatus"] = json!("failed");
        assert_eq!(check(&event).unwrap().kind, EventKind::RefundFailed);
        for (field, value) in [
            ("refundStatus", json!("succeeded")),
            ("refundedAmount", Value::Null),
            ("refundedAmount", json!("0.00")),
            ("refundedAmount", json!("1.01")),
            ("originalChargedAmount", Value::Null),
            ("originalChargedAmount", json!("2.00")),
            ("orderMerchantExternalId", json!("top_43")),
            ("currency", json!("CNY")),
            ("paymentId", Value::Null),
            ("paymentStatus", json!("failed")),
            (
                "orderMetadata",
                json!({"lmm_product_id":"other","lmm_merchant":c.merchant}),
            ),
        ] {
            let mut wrong = event.clone();
            wrong["data"][field] = value;
            assert!(check(&wrong).is_err(), "accepted mismatched {field}");
        }
        for (field, value) in [
            ("eventId", Value::Null),
            ("mode", json!("prod")),
            ("storeId", json!("other")),
        ] {
            let mut wrong = event.clone();
            wrong[field] = value;
            assert!(check(&wrong).is_err(), "accepted mismatched {field}");
        }
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_pancake(&raw, NOW * 1000);
        let mut tampered = raw.clone();
        tampered.push(b' ');
        assert!(verify(&tampered, signature.as_bytes(), &c, 42, "USD", 100, NOW).is_err());
    }

    #[test]
    fn legacy_pancake_preserves_original_reference_micros_and_credit() {
        use super::super::{FrozenPancakeQuote, verify_legacy_pancake};
        let mut c = channel("waffo_pancake");
        c.max_amount_minor = 1;
        c.credits_per_minor = 7;
        let quote = FrozenPancakeQuote {
            order_reference: "legacy_42_1793674367",
            currency: "USD",
            amount_micros: 1_234_567,
            credit_units: 7_654_321,
            source_store_id: Some("STO_fixture"),
            source_product_id: Some("PROD_original"),
        };
        let mut event = pancake_event();
        event["data"]["orderMerchantExternalId"] = json!(quote.order_reference);
        event["data"]["orderId"] = json!("ORD_original");
        event["data"]["amount"] = json!("5.00");
        event["data"]["listPrice"] = json!({"total":"5.00","taxAmount":"0.00"});
        event["data"]["chargedAmount"] = json!("1.234567000");
        event["data"]
            .as_object_mut()
            .unwrap()
            .remove("orderMetadata");
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_pancake(&raw, NOW * 1000);
        let verified = verify_legacy_pancake(&raw, signature.as_bytes(), &c, &quote, NOW).unwrap();
        assert_eq!(verified.amount_micros, 1_234_567);
        assert_eq!(verified.credit_units, 7_654_321);
        assert_eq!(verified.order_id, "ORD_original");
        assert_eq!(verified.payment_id.as_deref(), Some("PAY_fixture"));
        assert_eq!(
            verified.payload_sha256,
            <[u8; 32]>::from(Sha256::digest(&raw))
        );
        // Historical admission must not broaden the native top_{id}/cent contract.
        assert!(verify(&raw, signature.as_bytes(), &c, 42, "USD", 123, NOW).is_err());

        // The old wallet contract did not bind merchant metadata. Preserve
        // the historical product binding, not the current checkout product.
        event["data"]["orderMetadata"] = json!({
            "lmm_product_id":"PROD_original", "lmm_merchant":"original_merchant"
        });
        event["data"]["chargedAmount"] = json!("1234567e-6");
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_pancake(&raw, NOW * 1000);
        assert_eq!(
            verify_legacy_pancake(&raw, signature.as_bytes(), &c, &quote, NOW)
                .unwrap()
                .amount_micros,
            1_234_567
        );

        event.as_object_mut().unwrap().remove("id");
        event["data"].as_object_mut().unwrap().remove("paymentId");
        event["data"]
            .as_object_mut()
            .unwrap()
            .remove("chargedAmount");
        event["data"].as_object_mut().unwrap().remove("listPrice");
        event["data"]["amount"] = json!("1.234567000");
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_pancake(&raw, NOW * 1000);
        let old = verify_legacy_pancake(&raw, signature.as_bytes(), &c, &quote, NOW).unwrap();
        assert_eq!(old.event_id, "payment_fixture");
        assert_eq!(old.payment_id, None);
        assert_eq!(old.order_id, "ORD_original");
    }

    #[test]
    fn legacy_pancake_rejects_signed_mismatches_and_untrusted_bytes() {
        use super::super::{FrozenPancakeQuote, verify_legacy_pancake};
        let c = channel("waffo_pancake");
        let quote = FrozenPancakeQuote {
            order_reference: "legacy_original",
            currency: "USD",
            amount_micros: 1_234_567,
            credit_units: 91,
            source_store_id: Some("STO_fixture"),
            source_product_id: Some("PROD_original"),
        };
        let mut event = pancake_event();
        event["data"]["orderMerchantExternalId"] = json!(quote.order_reference);
        event["data"]["orderId"] = json!("ORD_original");
        event["data"]["amount"] = json!("1.234567");
        event["data"]["chargedAmount"] = json!("1.234567");
        event["data"]["orderMetadata"] = json!({"lmm_product_id":"PROD_original"});
        for (path, value) in [
            ("/storeId", json!("STO_other")),
            ("/mode", json!("prod")),
            ("/eventType", json!("subscription.activated")),
            ("/data/orderMerchantExternalId", json!("legacy_other")),
            ("/data/currency", json!("CNY")),
            ("/data/chargedAmount", json!("1.234566")),
            ("/data/chargedAmount", json!("1.234568")),
            ("/data/chargedAmount", json!("1.2345671")),
            ("/data/chargedAmount", json!("0")),
            ("/data/chargedAmount", json!(1.234567)),
            ("/data/paymentStatus", json!("failed")),
            ("/data/orderStatus", json!("pending")),
            ("/data/orderMetadata/lmm_product_id", json!("PROD_other")),
            ("/data/orderMetadata/lmm_product_id", json!("")),
        ] {
            let mut changed = event.clone();
            *changed.pointer_mut(path).unwrap() = value;
            let raw = serde_json::to_vec(&changed).unwrap();
            let signature = signed_pancake(&raw, NOW * 1000);
            assert!(
                verify_legacy_pancake(&raw, signature.as_bytes(), &c, &quote, NOW).is_err(),
                "{path}"
            );
        }
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_pancake(&raw, NOW * 1000);
        assert!(verify_legacy_pancake(&raw, signature.as_bytes(), &c, &quote, NOW + 2701).is_err());
        let mut changed = raw.clone();
        changed.push(b' ');
        assert!(verify_legacy_pancake(&changed, signature.as_bytes(), &c, &quote, NOW).is_err());
        let duplicate = format!(
            "{{\"id\":\"duplicate\",{}",
            std::str::from_utf8(&raw[1..]).unwrap()
        );
        let signature = signed_pancake(duplicate.as_bytes(), NOW * 1000);
        assert!(
            verify_legacy_pancake(duplicate.as_bytes(), signature.as_bytes(), &c, &quote, NOW)
                .is_err()
        );
        event["data"]["listPrice"] = json!("1.234567");
        event["data"]
            .as_object_mut()
            .unwrap()
            .remove("chargedAmount");
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_pancake(&raw, NOW * 1000);
        assert!(verify_legacy_pancake(&raw, signature.as_bytes(), &c, &quote, NOW).is_err());
    }

    #[test]
    fn pancake_missing_charge_cannot_be_replaced_by_a_catalog_or_legacy_amount() {
        let c = channel("waffo_pancake");
        for key in ["listPrice", "paymentTimestamp", "chargedAmount"] {
            let mut event = pancake_event();
            event["data"]
                .as_object_mut()
                .unwrap()
                .remove("chargedAmount");
            event["data"][key] = if key == "chargedAmount" {
                Value::Null
            } else {
                json!("present")
            };
            let raw = serde_json::to_vec(&event).unwrap();
            let signature = signed_pancake(&raw, NOW * 1000);
            assert!(verify(&raw, signature.as_bytes(), &c, 42, "USD", 100, NOW).is_err());
        }
    }

    #[test]
    fn pancake_respects_provider_retry_window_and_signed_store() {
        let c = channel("waffo_pancake");
        let raw = serde_json::to_vec(&pancake_event()).unwrap();
        for (delta, accepted) in [
            (0, true),
            (-31 * 60 * 1000, true),
            (-46 * 60 * 1000, false),
            (120_000, false),
        ] {
            let signature = signed_pancake(&raw, NOW * 1000 + delta);
            assert_eq!(
                verify(&raw, signature.as_bytes(), &c, 42, "USD", 100, NOW).is_ok(),
                accepted
            );
        }
        let mut changed = pancake_event();
        changed["storeId"] = json!("other_store");
        let changed = serde_json::to_vec(&changed).unwrap();
        let signature = signed_pancake(&changed, NOW * 1000);
        assert!(verify(&changed, signature.as_bytes(), &c, 42, "USD", 100, NOW).is_err());
        let mut changed = pancake_event();
        changed["data"]["chargedAmount"] = json!("0.01");
        let changed = serde_json::to_vec(&changed).unwrap();
        assert!(
            verify(
                &changed,
                signed_pancake(&changed, NOW * 1000).as_bytes(),
                &c,
                42,
                "USD",
                100,
                NOW
            )
            .is_err()
        );
    }

    #[test]
    fn fastpay_is_not_a_provider_or_epay_method() {
        assert!(!channel("fastpay").validate());
        let mut c = channel("epay");
        c.verification.payment_type = "FastPay".into();
        assert!(!c.validate());
    }

    #[tokio::test]
    async fn topup_rejects_internal_tenders_even_on_an_epay_channel() {
        use crate::{internal_rpc::pb, payments::offers::OfferSource};

        // Both direct calls must reject the channel before opening a transaction.
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgresql://synthetic:synthetic@127.0.0.1:1/synthetic")
            .unwrap();
        pool.close().await;
        for method in ["Balance", "wallet", "CREDITS", "quota"] {
            assert!(!channel(method).external_topup());
            let external = channel("epay");
            let mut reserved = external.clone();
            reserved.id = 8;
            reserved.verification.payment_type = method.into();
            let source = OfferSource {
                store: PaymentsStore::new(pool.clone(), vec![external, reserved]).unwrap(),
                topup_prepare: true,
                subscription_orders: true,
            };
            let offers = source.topups();
            assert!(offers[0].configured);
            assert!(!offers[1].configured);
            assert!(matches!(
                source.store.quote_discount("fixture", 8, 500_000, "").await,
                Err(Error::Denied)
            ));
            let request = pb::PrepareTopupRequest {
                mutation: Some(pb::MutationContext {
                    idempotency_key: "reserved_tender_test".into(),
                    expected_version: None,
                }),
                account_id: 1,
                payment_channel_id: 8,
                currency: "CNY".into(),
                amount_minor: 100,
                requested_credit_units: 0,
            };
            assert_eq!(
                source.store.prepare("fixture", request).await,
                Err(Error::Denied)
            );
        }
    }

    #[test]
    fn waffo_both_environments_require_independent_account_binding() {
        let mut c = channel("waffo");
        assert!(c.validate());
        c.environment = "live".into();
        assert!(c.validate());
        c.verification.waffo_inquiry = None;
        assert!(!c.validate());
        c.environment = "test".into();
        assert!(!c.validate());
    }

    #[tokio::test]
    async fn products_share_one_merchant_secret_but_not_cross_environment() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgresql://synthetic:synthetic@127.0.0.1:1/synthetic")
            .unwrap();
        let a = channel("creem");
        let mut b = a.clone();
        b.id = 8;
        b.verification.product_id = "prod_second".into();
        assert!(PaymentsStore::new(pool.clone(), vec![a.clone(), b.clone()]).is_ok());
        b.environment = "live".into();
        assert!(PaymentsStore::new(pool, vec![a, b]).is_err());
    }

    #[sqlx::test(migrations = false)]
    async fn legacy_frozen_credit_replay_and_native_order_collision(pool: sqlx::PgPool) {
        use crate::{billing::ledger::Outcome, identity::IdentityStore, internal_rpc::pb};
        crate::core_schema::init(&pool).await.unwrap();
        let identity = IdentityStore::from_pool(pool.clone());
        let session = identity.bootstrap_user(7301, 0).await.unwrap();
        let account = identity
            .authorize(&session.secret)
            .await
            .unwrap()
            .owner_account_id;
        let opening = json!({"migration_id":"legacy-test-opening", "source_entity_key":"user:1901",
            "source_archive_sha256":"aa".repeat(32), "mapping_sha256":"bb".repeat(32),
            "source_row_sha256":"cc".repeat(32), "observed_at":1700000000,
            "account_id":account, "available_units":0, "reserved_units":0, "affiliate_units":0});
        let mut opening_tx = pool.begin().await.unwrap();
        sqlx::raw_sql(
            "SET TRANSACTION ISOLATION LEVEL SERIALIZABLE; SET LOCAL synchronous_commit=on",
        )
        .execute(&mut *opening_tx)
        .await
        .unwrap();
        sqlx::query("SELECT core_billing.import_opening_balance($1)")
            .bind(sqlx::types::Json(opening))
            .execute(&mut *opening_tx)
            .await
            .unwrap();
        opening_tx.commit().await.unwrap();
        let mut c = channel("waffo_pancake");
        c.credits_per_minor = 7;
        c.max_amount_minor = 1;
        let store = PaymentsStore::new(pool.clone(), vec![c.clone()]).unwrap();
        let basis_id = format!("legacy_{}", "11".repeat(32));
        sqlx::query("INSERT INTO core_payments.legacy_bases(id,opening_migration_id,opening_entity_key,source_archive_sha256,source_order_id,source_user_id,source_row_sha256,review_sha256,user_id,account_id,provider,channel_id,merchant,environment,currency,order_reference,store_id,source_product_id,amount_micros,credit_units,discount_code_id,source_status,failure_reason) VALUES($1,'legacy-test-opening','user:1901',$2,123,1901,decode(repeat('cc',32),'hex'),decode(repeat('dd',32),'hex'),7301,$3,'waffo_pancake',$4,$5,'test','USD','old_checkout_123','STO_fixture','PROD_fixture',1234567,7654321,17,'failed','checkout_timeout')")
            .bind(&basis_id).bind("aa".repeat(32)).bind(account).bind(c.id).bind(&c.merchant)
            .execute(&pool).await.unwrap();
        let balance = || async {
            sqlx::query_scalar::<_, i64>("SELECT b.balance_units FROM core_billing.balance_state b JOIN core_billing.ledger_accounts a ON a.id=b.ledger_account_id WHERE a.owner_account_id=$1 AND a.bucket='wallet'")
                .bind(account).fetch_one(&pool).await.unwrap()
        };
        use pb::core_payments_server::CorePayments;
        fn rpc_request<T>(body: T) -> tonic::Request<T> {
            let mut r = tonic::Request::new(body);
            r.metadata_mut().insert(
                "authorization",
                "Bearer 0123456789abcdef0123456789abcdef".parse().unwrap(),
            );
            r.metadata_mut()
                .insert("x-lmm-protocol", "1".parse().unwrap());
            r
        }
        let rpc = crate::payments::rpc::PaymentsRpc::new(
            store.clone(),
            b"0123456789abcdef0123456789abcdef",
            crate::payments::rpc::Permissions {
                legacy_proof_ingress: true,
                proof_read: true,
                legacy_credit_evidence: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut event = pancake_event();
        event["data"]["orderMerchantExternalId"] = json!("old_checkout_123");
        event["data"]["chargedAmount"] = json!("1.234567");
        event["data"].as_object_mut().unwrap().remove("paymentId");
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_pancake(&raw, super::super::now().unwrap() * 1000);
        let admitted = rpc
            .accept_legacy_provider_proof(rpc_request(pb::AcceptLegacyProviderProofRequest {
                payment_channel_id: c.id,
                order_reference: "old_checkout_123".into(),
                signed_payload: raw.clone(),
                signature: signature.as_bytes().to_vec(),
            }))
            .await
            .unwrap()
            .into_inner();
        let proof = admitted.proof_id.clone();
        assert_eq!(admitted.basis_id, basis_id);
        assert_eq!(balance().await, 0, "admission must not post money");
        assert_eq!(
            store
                .admit_legacy_pancake(c.id, "old_checkout_123", &raw, signature.as_bytes())
                .await
                .unwrap()
                .proof_id,
            proof
        );
        let payload_hash = Sha256::digest(&raw);
        let recovered = store
            .get_legacy_proof(c.id, "old_checkout_123", "delivery_fixture", &payload_hash)
            .await
            .unwrap();
        let recovered_wire = rpc
            .get_legacy_provider_proof(rpc_request(pb::GetLegacyProviderProofRequest {
                payment_channel_id: c.id,
                order_reference: "old_checkout_123".into(),
                provider_event_id: "delivery_fixture".into(),
                payload_sha256: payload_hash.to_vec(),
            }))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(recovered_wire, admitted);
        assert_eq!(recovered.proof_id, proof);
        assert_eq!(recovered.basis_id, basis_id);
        assert!(recovered.accepted_unix_seconds > 0);
        assert_eq!(recovered.order_id, "ORD_fixture");
        assert_eq!(recovered.payment_id, None);
        assert_eq!(
            store
                .get_legacy_proof(c.id, "old_checkout_123", "delivery_fixture", &[0; 32])
                .await,
            Err(Error::Conflict)
        );
        assert_eq!(
            store
                .get_legacy_proof(
                    c.id,
                    "another_original_order",
                    "delivery_fixture",
                    &payload_hash
                )
                .await,
            Err(Error::NotFound)
        );
        // Rotation after acceptance must not make the durable proof depend on
        // the old signature key or a fresh timestamp. Ingress still verifies.
        let mut rotated = c.clone();
        rotated.webhook_secrets = vec![
            PrivateKey::new(&mut StdRng::seed_from_u64(43), 2048)
                .unwrap()
                .to_public_key()
                .to_public_key_pem(Default::default())
                .unwrap(),
        ];
        let recovery_store = PaymentsStore::new(pool.clone(), vec![rotated]).unwrap();
        assert_eq!(
            recovery_store
                .get_legacy_proof(c.id, "old_checkout_123", "delivery_fixture", &payload_hash)
                .await
                .unwrap(),
            recovered
        );
        assert!(
            recovery_store
                .admit_legacy_pancake(c.id, "old_checkout_123", &raw, signature.as_bytes())
                .await
                .is_err()
        );
        assert_eq!(balance().await, 0);
        let credited_wire = rpc
            .credit_legacy_topup(rpc_request(pb::CreditLegacyTopupRequest {
                mutation: Some(pb::MutationContext {
                    idempotency_key: "legacy_apply_original_123".into(),
                    expected_version: None,
                }),
                proof_id: proof.clone(),
            }))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(
            credited_wire.state,
            pb::PaymentReceiptState::CreditApplied as i32
        );
        assert!(credited_wire.journal_id > 0 && credited_wire.rejection_code.is_empty());
        let first = store
            .apply_legacy_payment(&proof, "legacy_apply_original_123")
            .await
            .unwrap();
        assert_eq!(credited_wire.operation_id, first.operation_id);
        assert_eq!(credited_wire.proof_id, first.proof_id);
        assert!(matches!(first.outcome, Outcome::Posted { .. }));
        assert_eq!(
            balance().await,
            7_654_321,
            "use exact original units regardless of current rate/cap"
        );
        assert_eq!(
            store
                .apply_legacy_payment(&proof, "legacy_apply_original_123")
                .await
                .unwrap(),
            first
        );
        assert_eq!(
            store
                .apply_legacy_payment(&proof, "legacy_apply_other_key_123")
                .await
                .unwrap(),
            first
        );
        event["id"] = json!("payment_later_delivery");
        event["eventId"] = json!("payment_later_delivery");
        event["data"]["paymentId"] = json!("PAY_late_alias");
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_pancake(&raw, super::super::now().unwrap() * 1000);
        let later = store
            .admit_legacy_pancake(c.id, "old_checkout_123", &raw, signature.as_bytes())
            .await
            .unwrap()
            .proof_id;
        assert_eq!(
            store
                .apply_legacy_payment(&later, "legacy_apply_original_123")
                .await
                .unwrap(),
            first
        );
        assert_eq!(
            rpc.credit_legacy_topup(rpc_request(pb::CreditLegacyTopupRequest {
                mutation: Some(pb::MutationContext {
                    idempotency_key: "legacy_apply_original_123".into(),
                    expected_version: None
                }),
                proof_id: later.clone()
            }))
            .await
            .unwrap()
            .into_inner(),
            credited_wire
        );
        assert_eq!(
            store
                .apply_legacy_payment(&later, "legacy_apply_later_proof")
                .await
                .unwrap(),
            first
        );
        assert_eq!(balance().await, 7_654_321);
        let uses: i64 = sqlx::query_scalar("SELECT count(*) FROM core_payments.legacy_discount_consumptions WHERE discount_code_id=17")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(uses, 1);
        let native = store
            .prepare_personal(
                &session.secret,
                pb::PreparePersonalTopupRequest {
                    discount_code: String::new(),
                    requested_credit_units: 0,
                    mutation: Some(pb::MutationContext {
                        idempotency_key: "native_collision_prepare".into(),
                        expected_version: None,
                    }),
                    payment_channel_id: c.id,
                    currency: c.currency.clone(),
                    amount_minor: 1,
                },
            )
            .await
            .unwrap();
        event["id"] = json!("payment_native_collision");
        event["eventId"] = json!("payment_native_collision");
        event["data"]["orderMerchantExternalId"] = json!(format!("top_{}", native.intent_id));
        event["data"]["paymentId"] = json!("PAY_different_native");
        event["data"]["chargedAmount"] = json!("0.01");
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_pancake(&raw, super::super::now().unwrap() * 1000);
        let result = store
            .accept_proof(pb::AcceptProviderProofRequest {
                intent_id: native.intent_id,
                evidence: Some(pb::ProviderEvidence {
                    payment: Some(pb::ExternalPaymentReference {
                        provider: c.provider,
                        merchant: c.merchant,
                        environment: c.environment,
                        transaction: "PAY_different_native".into(),
                    }),
                    signed_payload: raw,
                    signature: signature.into_bytes(),
                    provider_event_id: "payment_native_collision".into(),
                    accepted_proof_id: String::new(),
                }),
            })
            .await;
        assert_eq!(
            result,
            Err(Error::Conflict),
            "same original ORD cannot credit a native intent via another PAY"
        );
        assert_eq!(balance().await, 7_654_321);
    }

    #[sqlx::test]
    #[ignore = "requires an explicitly isolated PostgreSQL DATABASE_URL"]
    async fn postgres_gateway_proof_credit_and_personal_payer(pool: sqlx::PgPool) {
        use crate::{identity::IdentityStore, internal_rpc::pb};
        use std::time::{SystemTime, UNIX_EPOCH};
        crate::core_schema::init(&pool).await.unwrap();
        let identity = IdentityStore::from_pool(pool.clone());
        let session = identity.bootstrap_user(7301, 0).await.unwrap();
        let admin = identity.bootstrap_user(7302, 5).await.unwrap();
        let payer = identity
            .authorize(&session.secret)
            .await
            .unwrap()
            .owner_account_id;
        let mutation = |key: String| {
            Some(pb::MutationContext {
                idempotency_key: key,
                expected_version: None,
            })
        };
        for (index, profile) in [
            "epay",
            "epay_ldc",
            "creem",
            "waffo",
            "waffo_pancake",
            "coinbase",
        ]
        .into_iter()
        .enumerate()
        {
            let provider = if profile == "epay_ldc" {
                "epay"
            } else {
                profile
            };
            let mut c = channel(provider);
            c.id = index as i64 + 1;
            if profile == "epay_ldc" {
                c.currency = "LDC".into();
                c.verification.endpoint = "https://credit.linux.do/epay".into();
                c.verification.payment_type = "epay".into();
            }
            let inquiry = if provider == "waffo" {
                let fixture =
                    crate::payments::waffo::tests::Fixture::start(rsa_key().clone()).await;
                c.verification.waffo_inquiry = Some(std::sync::Arc::new(fixture.inquiry()));
                Some(fixture)
            } else {
                None
            };
            let store = PaymentsStore::new(pool.clone(), vec![c.clone()]).unwrap();
            let intent = store
                .prepare_personal(
                    &session.secret,
                    pb::PreparePersonalTopupRequest {
                        discount_code: String::new(),
                        requested_credit_units: 0,
                        mutation: mutation(format!("gateway_personal_quote_{profile}")),
                        payment_channel_id: c.id,
                        currency: c.currency.clone(),
                        amount_minor: 100,
                    },
                )
                .await
                .unwrap();
            assert_eq!(intent.account_id, payer);
            assert_eq!(intent.credit_units, 500_000);
            assert_eq!(
                store
                    .prepare_personal(
                        &session.secret,
                        pb::PreparePersonalTopupRequest {
                            discount_code: String::new(),
                            requested_credit_units: 0,
                            mutation: mutation(format!("gateway_personal_quote_{profile}")),
                            payment_channel_id: c.id,
                            currency: c.currency.clone(),
                            amount_minor: 101,
                        }
                    )
                    .await,
                Err(Error::Conflict),
            );
            let order = format!("top_{}", intent.intent_id);
            let now = i64::try_from(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            )
            .unwrap();
            let (raw, signature) = match provider {
                "epay" => {
                    let checkout = store.epay_checkout(intent.intent_id).await.unwrap();
                    assert_eq!(
                        checkout,
                        store.epay_checkout(intent.intent_id).await.unwrap()
                    );
                    assert_eq!(checkout.order_id, order);
                    assert!(!checkout.checkout_url.contains(SECRET));
                    assert_eq!(
                        checkout.method,
                        if profile == "epay_ldc" { "POST" } else { "GET" }
                    );
                    let mut values = BTreeMap::from([
                        ("pid".into(), c.merchant.clone()),
                        ("type".into(), c.verification.payment_type.clone()),
                        ("out_trade_no".into(), order.clone()),
                        ("trade_no".into(), format!("trade_pg_{profile}")),
                        ("money".into(), "1.00".into()),
                        ("trade_status".into(), "TRADE_SUCCESS".into()),
                        ("sign_type".into(), "MD5".into()),
                    ]);
                    if profile == "epay_ldc" {
                        values.remove("sign_type");
                    }
                    let signature = epay_signature(&values, SECRET);
                    values.insert("sign".into(), signature.clone());
                    (
                        form_urlencoded::Serializer::new(String::new())
                            .extend_pairs(values)
                            .finish()
                            .into_bytes(),
                        signature,
                    )
                }
                "creem" => {
                    let mut event = creem_event();
                    event["object"]["request_id"] = json!(order);
                    signed_creem(&event)
                }
                "coinbase" => {
                    let mut event = coinbase_event();
                    event["metadata"]["lmm_order_id"] = json!(order);
                    event["metadata"]["lmm_core_intent_id"] = json!(intent.intent_id.to_string());
                    let raw = serde_json::to_vec(&event).unwrap();
                    let signature = signed_coinbase(&raw, now);
                    (raw, signature)
                }
                "waffo" => {
                    let raw = serde_json::to_vec(&json!({"eventType":"PAYMENT_NOTIFICATION", "result":{
                        "merchantOrderId":order, "paymentRequestId":order, "acquiringOrderId":"acq_pg",
                        "orderStatus":"PAY_SUCCESS", "orderCurrency":"USD", "orderAmount":"1.00",
                        "merchantInfo":{"merchantId":c.merchant}}})).unwrap();
                    let signature = signed_rsa(&raw);
                    (raw, signature)
                }
                "waffo_pancake" => {
                    let mut event = pancake_event();
                    event["data"]["orderMerchantExternalId"] = json!(order);
                    let raw = serde_json::to_vec(&event).unwrap();
                    let signature = signed_pancake(&raw, now * 1000);
                    (raw, signature)
                }
                _ => unreachable!(),
            };
            let facts = verify(
                &raw,
                signature.as_bytes(),
                &c,
                intent.intent_id,
                &c.currency,
                100,
                now,
            )
            .unwrap();
            let mut evidence = pb::ProviderEvidence {
                payment: Some(pb::ExternalPaymentReference {
                    provider: provider.into(),
                    merchant: c.merchant.clone(),
                    environment: "test".into(),
                    transaction: facts.transaction,
                }),
                signed_payload: raw,
                signature: signature.into_bytes(),
                provider_event_id: facts.event_id,
                accepted_proof_id: String::new(),
            };
            let accept = pb::AcceptProviderProofRequest {
                intent_id: intent.intent_id,
                evidence: Some(evidence.clone()),
            };
            if let Some(inquiry) = &inquiry {
                inquiry.reply(crate::payments::waffo::tests::payment_response(
                    &order,
                    "acq_pg",
                    "different_merchant",
                ));
                assert_eq!(
                    store.accept_proof(accept.clone()).await,
                    Err(Error::Conflict)
                );
                let bound: Option<String> = sqlx::query_scalar(
                    "SELECT provider_transaction FROM core_payments.intents WHERE id=$1",
                )
                .bind(intent.intent_id)
                .fetch_one(&pool)
                .await
                .unwrap();
                assert!(
                    bound.is_none(),
                    "an inquiry mismatch must not bind or credit the intent"
                );
                inquiry.reply(crate::payments::waffo::tests::payment_response(
                    &order,
                    "acq_pg",
                    &c.merchant,
                ));
            }
            let proof = store.accept_proof(accept.clone()).await.unwrap();
            if let Some(inquiry) = &inquiry {
                assert_eq!(inquiry.calls(), 2);
                inquiry.reply(json!({"code":"E0001"}));
            }
            assert_eq!(store.accept_proof(accept).await.unwrap(), proof);
            if let Some(inquiry) = &inquiry {
                assert_eq!(
                    inquiry.calls(),
                    2,
                    "durable proof replay must not query the provider again"
                );
            }
            let before: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM core_billing.ledger_journals WHERE kind='credit'",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(
                before, index as i64,
                "proof admission must not create credit"
            );
            evidence.accepted_proof_id = proof.proof_id;
            let request = pb::CreditTopupRequest {
                mutation: mutation(format!("gateway_credit_{profile}_01")),
                intent_id: intent.intent_id,
                evidence: Some(evidence.clone()),
            };
            let credited = store.credit(request.clone()).await.unwrap();
            assert_eq!(credited.state, 1);
            assert_eq!(store.credit(request).await.unwrap(), credited);
            let other = store
                .prepare_personal(
                    &session.secret,
                    pb::PreparePersonalTopupRequest {
                        discount_code: String::new(),
                        requested_credit_units: 0,
                        mutation: mutation(format!("gateway_other_quote_{profile}")),
                        payment_channel_id: c.id,
                        currency: c.currency.clone(),
                        amount_minor: 100,
                    },
                )
                .await
                .unwrap();
            assert!(
                store
                    .credit(pb::CreditTopupRequest {
                        mutation: mutation(format!("gateway_reuse_{profile}_01")),
                        intent_id: other.intent_id,
                        evidence: Some(evidence)
                    })
                    .await
                    .is_err()
            );
        }
        let journals: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM core_billing.ledger_journals WHERE kind='credit'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(journals, 6);
        let balance: i64 = sqlx::query_scalar("SELECT balance_units FROM core_billing.balance_state b JOIN core_billing.ledger_accounts a ON a.id=b.ledger_account_id WHERE a.owner_account_id=$1 AND a.bucket='wallet'")
            .bind(payer).fetch_one(&pool).await.unwrap();
        assert_eq!(balance, 3_000_000);
        let unbalanced: i64 = sqlx::query_scalar("SELECT count(*) FROM (SELECT journal_id FROM core_billing.ledger_entries GROUP BY journal_id HAVING sum(delta_units)<>0) AS broken")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(unbalanced, 0);
        let statistics = crate::history_read::HistoryStore::new(pool.clone())
            .site_statistics(&admin.secret)
            .await
            .unwrap();
        assert_eq!(statistics.total_balance_credits, "3000000");
        assert_eq!(statistics.recharge.confirmed_orders, 6);
        let virtual_units = &statistics.recharge.virtual_units;
        assert_eq!(virtual_units.len(), 1);
        assert_eq!(virtual_units[0].currency, "LDC");
        assert_eq!(virtual_units[0].gross_amount_micros, "1000000");
        assert_eq!(virtual_units[0].net_amount_micros, "1000000");
        assert_eq!(virtual_units[0].orders, 1);
        let cash = &statistics.recharge.currencies;
        assert_eq!(cash.len(), 2);
        assert_eq!(
            (
                &cash[0].currency[..],
                &cash[0].gross_amount_micros[..],
                cash[0].orders
            ),
            ("CNY", "1000000", 1)
        );
        assert_eq!(
            (
                &cash[1].currency[..],
                &cash[1].gross_amount_micros[..],
                cash[1].orders
            ),
            ("USD", "4000000", 4)
        );
        sqlx::query(
            "UPDATE core_identity.credentials SET revoked_at=clock_timestamp() WHERE user_id=7301",
        )
        .execute(&pool)
        .await
        .unwrap();
        let mut c = channel("epay");
        c.id = 1;
        let store = PaymentsStore::new(pool, vec![c]).unwrap();
        assert_eq!(
            store
                .prepare_personal(
                    &session.secret,
                    pb::PreparePersonalTopupRequest {
                        discount_code: String::new(),
                        requested_credit_units: 0,
                        mutation: mutation("gateway_personal_quote_epay".into()),
                        payment_channel_id: 1,
                        currency: "CNY".into(),
                        amount_minor: 100,
                    }
                )
                .await,
            Err(Error::Denied)
        );
    }
    mod referral_runtime {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/common/runtime.rs"
        ));
    }

    /// Complete frozen pending contract -> RSA ingress -> real ledger credit -> tail.
    #[sqlx::test]
    async fn legacy_referral_cash_store(pool: sqlx::PgPool) {
        use crate::{billing::ledger::Ledger, identity::IdentityStore};
        crate::core_schema::init(&pool).await.unwrap();
        let identity = IdentityStore::from_pool(pool.clone());
        let mut accounts = Vec::new();
        let mut payer_secret = String::new();
        for user in [101, 102] {
            let issued = identity.bootstrap_user(user, 0).await.unwrap();
            if user == 101 {
                payer_secret = issued.secret.clone();
            }
            accounts.push(
                identity
                    .authorize(&issued.secret)
                    .await
                    .unwrap()
                    .owner_account_id,
            );
        }
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
            .execute(&mut *tx)
            .await
            .unwrap();
        for (user, account) in [101, 102].into_iter().zip(&accounts) {
            sqlx::query("SELECT core_billing.import_opening_balance($1)")
                .bind(json!({"migration_id":"synthetic-referral","source_archive_sha256":"a".repeat(64),
                    "mapping_sha256":"b".repeat(64),"source_row_sha256":"c".repeat(64),
                    "source_entity_key":format!("user:{user}"),"account_id":account,"observed_at":1,
                    "available_units":0,"reserved_units":0,"affiliate_units":0}))
                .execute(&mut *tx).await.unwrap();
        }
        tx.commit().await.unwrap();
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/legacy_referrals_fixture.py");
        let plan = std::process::Command::new("python3")
            .arg(fixture)
            .output()
            .unwrap();
        assert!(
            plan.status.success(),
            "{}",
            String::from_utf8_lossy(&plan.stderr)
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            std::str::from_utf8(&plan.stdout).unwrap(),
        ))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql("INSERT INTO core_console.options(key,value) VALUES('payment_setting.compliance_confirmed','true'),('payment_setting.compliance_terms_version','v1') ON CONFLICT(key) DO UPDATE SET value=EXCLUDED.value;")
            .execute(&pool).await.unwrap();
        let role = referral_runtime::RuntimeRole::create(&pool).await;
        role.optional("core_payments").await;
        let source_denied:bool=sqlx::query_scalar("SELECT NOT has_function_privilege($1,'core_referrals.delta(bigint,text,bigint)','EXECUTE') AND NOT has_function_privilege($1,'core_referrals.settle(bigint,text,text,text,bigint,bigint)','EXECUTE') AND NOT has_table_privilege($1,'core_referrals.contracts','INSERT,UPDATE,DELETE,TRUNCATE')").bind(&role.name).fetch_one(&pool).await.unwrap();
        assert!(source_denied);
        // A genuinely verified community-credit payment must not consume cash-first eligibility.
        use crate::internal_rpc::pb;
        let mut ldc = channel("epay");
        ldc.id = 8;
        ldc.currency = "LDC".into();
        ldc.verification.endpoint = "https://credit.linux.do/epay".into();
        ldc.verification.payment_type = "epay".into();
        let ldc_store = PaymentsStore::new(role.pool.clone(), vec![ldc.clone()]).unwrap();
        let intent = ldc_store
            .prepare(
                &payer_secret,
                pb::PrepareTopupRequest {
                    requested_credit_units: 0,
                    mutation: Some(pb::MutationContext {
                        idempotency_key: "referral-ldc-prepare-01".into(),
                        expected_version: None,
                    }),
                    account_id: accounts[0],
                    payment_channel_id: 8,
                    currency: "LDC".into(),
                    amount_minor: 1000,
                },
            )
            .await
            .unwrap();
        let transaction = "ldc_referral_transaction";
        let mut fields = BTreeMap::from([
            ("pid".into(), ldc.merchant.clone()),
            ("type".into(), "epay".into()),
            ("out_trade_no".into(), format!("top_{}", intent.intent_id)),
            ("trade_no".into(), transaction.into()),
            ("money".into(), "10.00".into()),
            ("trade_status".into(), "TRADE_SUCCESS".into()),
        ]);
        let signature = epay_signature(&fields, SECRET);
        fields.insert("sign".into(), signature.clone());
        let raw = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish()
            .into_bytes();
        let mut evidence = pb::ProviderEvidence {
            payment: Some(pb::ExternalPaymentReference {
                provider: "epay".into(),
                merchant: ldc.merchant.clone(),
                environment: "test".into(),
                transaction: transaction.into(),
            }),
            signed_payload: raw,
            signature: signature.into_bytes(),
            provider_event_id: stable_key(&[transaction, "TRADE_SUCCESS"]),
            accepted_proof_id: String::new(),
        };
        evidence.accepted_proof_id = ldc_store
            .accept_proof(pb::AcceptProviderProofRequest {
                intent_id: intent.intent_id,
                evidence: Some(evidence.clone()),
            })
            .await
            .unwrap()
            .proof_id;
        ldc_store
            .credit(pb::CreditTopupRequest {
                mutation: Some(pb::MutationContext {
                    idempotency_key: "referral-ldc-credit-01".into(),
                    expected_version: None,
                }),
                intent_id: intent.intent_id,
                evidence: Some(evidence),
            })
            .await
            .unwrap();
        let cash_source: Option<String> =
            sqlx::query_scalar("SELECT first_source FROM core_referrals.contracts WHERE id=1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(cash_source.is_none());
        sqlx::query("INSERT INTO core_payments.legacy_bases(id,opening_migration_id,source_archive_sha256,source_order_id,source_user_id,opening_entity_key,source_row_sha256,review_sha256,user_id,account_id,provider,channel_id,merchant,environment,currency,order_reference,store_id,source_product_id,amount_micros,credit_units,source_status) VALUES('legacy_'||repeat('d',64),'synthetic-referral',repeat('a',64),42,101,'user:101',decode(repeat('c',64),'hex'),decode(repeat('e',64),'hex'),101,$1,'waffo_pancake',7,'merchant_fixture','test','USD','top_42','STO_fixture','PROD_fixture',10000000,5000000,'pending')")
            .bind(accounts[0]).execute(&pool).await.unwrap();
        let store = PaymentsStore::new(role.pool.clone(), vec![channel("waffo_pancake")]).unwrap();
        let mut event = pancake_event();
        event["data"]["chargedAmount"] = json!("10.00");
        event["data"]["amount"] = json!("10.00");
        let raw = serde_json::to_vec(&event).unwrap();
        let signature = signed_pancake(&raw, super::super::now().unwrap() * 1000);
        let proof = store
            .admit_legacy_pancake(7, "top_42", &raw, signature.as_bytes())
            .await
            .unwrap();
        let receipt = store
            .apply_legacy_payment(&proof.proof_id, "synthetic-legacy-credit-1")
            .await
            .unwrap();
        assert!(matches!(
            receipt.outcome,
            crate::billing::ledger::Outcome::Posted { .. }
        ));
        store
            .apply_legacy_payment(&proof.proof_id, "synthetic-legacy-credit-1")
            .await
            .unwrap();
        store
            .apply_legacy_payment(&proof.proof_id, "synthetic-legacy-credit-2")
            .await
            .unwrap();
        let ledger = Ledger::from_pool(pool.clone());
        assert_eq!(
            ledger.balance(accounts[0]).await.unwrap().available_units,
            10000000
        );
        assert_eq!(
            ledger.balance(accounts[1]).await.unwrap().affiliate_units,
            1000000
        );
        let stage: String =
            sqlx::query_scalar("SELECT stage FROM core_referrals.contracts WHERE id=1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(stage, "first_top_up_completed");
        crate::core_schema::check(&pool).await.unwrap();
        drop(store);
        drop(ldc_store);
        role.cleanup().await;
    }
}
