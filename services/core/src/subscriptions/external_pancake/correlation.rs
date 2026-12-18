//! Current Pancake subscription charges and paid periods are separate signed
//! events. Only verified events for one frozen order participate in this join.
use super::*;
use crate::payments::subscription_pancake::{Verified, date};

pub(super) fn key(envelope: &Value, wire: &str) -> Result<String> {
    let kind = envelope["eventType"].as_str().ok_or(Error::Invalid)?;
    if !kind.starts_with("subscription.") || envelope.get("eventId").is_none() {
        return Ok(wire.to_owned());
    }
    // An entity id repeats across renewals. Some business ids contain ISO
    // timestamps, which cannot be used directly as provider identifiers.
    let business = envelope["eventId"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
        .ok_or(Error::Invalid)?;
    let digest = Sha256::digest(format!("{kind}\0{business}").as_bytes());
    Ok(format!("pce_{}", crate::hex_codec::encode(digest)))
}

#[derive(Clone, Debug, PartialEq)]
enum Observation {
    Charge(String),
    Period(i64, i64),
}
#[derive(Debug)]
struct Half {
    order: String,
    number: Option<i64>,
    created: i64,
    fact: Observation,
}
fn half(event: &Value, billing: &str) -> Result<Option<Half>> {
    let data = &event["data"];
    let fact = match event["eventType"].as_str() {
        Some("subscription.payment_succeeded")
            if data["currentPeriodStart"].is_null() && data["currentPeriodEnd"].is_null() =>
        {
            Observation::Charge(
                data["paymentId"]
                    .as_str()
                    .filter(|v| !v.is_empty())
                    .ok_or(Error::Invalid)?
                    .to_owned(),
            )
        }
        Some("subscription.activated" | "subscription.renewed" | "subscription.recovered")
            if !data["currentPeriodStart"].is_null() || !data["currentPeriodEnd"].is_null() =>
        {
            if data["billingPeriod"].as_str() != Some(billing) {
                return Err(Error::Conflict);
            }
            let parse = |k: &str| date(data[k].as_str().ok_or(Error::Invalid)?).map_err(pay_error);
            let (start, end) = (parse("currentPeriodStart")?, parse("currentPeriodEnd")?);
            if start <= 0 || end <= start {
                return Err(Error::Invalid);
            }
            Observation::Period(start, end)
        }
        _ => return Ok(None),
    };
    let number = if data["periodNumber"].is_null() {
        None
    } else {
        Some(
            data["periodNumber"]
                .as_i64()
                .filter(|n| *n > 0)
                .ok_or(Error::Invalid)?,
        )
    };
    let created = date(event["timestamp"].as_str().ok_or(Error::Invalid)?).map_err(pay_error)?;
    if created <= 0 {
        return Err(Error::Invalid);
    }
    Ok(Some(Half {
        order: data["orderId"].as_str().ok_or(Error::Invalid)?.to_owned(),
        number,
        created,
        fact,
    }))
}
impl Half {
    fn matches(&self, other: &Self) -> bool {
        self.order == other.order
            && match (self.number, other.number) {
                (Some(a), Some(b)) => a == b,
                _ => self.created.abs_diff(other.created) <= 180,
            }
    }
    fn join(&self, other: &Self) -> Result<Option<(String, i64, i64)>> {
        if !self.matches(other) {
            return Ok(None);
        }
        match (&self.fact, &other.fact) {
            (Observation::Charge(id), Observation::Period(start, end))
            | (Observation::Period(start, end), Observation::Charge(id)) => {
                Ok(Some((id.clone(), *start, *end)))
            }
            (a, b) if a == b => Ok(None),
            _ => Err(Error::Conflict),
        }
    }
}

pub(super) async fn correlate(
    tx: &mut PgConnection,
    id: &str,
    event: &Value,
    billing: &str,
    v: &mut Verified,
) -> Result<()> {
    let Some(current) = half(event, billing)? else {
        return Ok(());
    };
    let mut match_found = None;
    // Rows are admitted only after RSA verification under this order's
    // immutable merchant, mode, SKU and external reference. Process under
    // the existing per-account lock, in the same transaction as the grant.
    let prior:Vec<Value>=sqlx::query_scalar(
        "SELECT convert_from(signed_payload,'UTF8')::jsonb FROM core_subscriptions.pancake_events
         WHERE order_id=$1 AND kind IN ('state','checkout')
         AND (abs(event_created-$2)<=180 OR ($3::bigint IS NOT NULL AND
           convert_from(signed_payload,'UTF8')::jsonb #>> '{data,periodNumber}'=($3::bigint)::text))"
    ).bind(id).bind(current.created).bind(current.number).fetch_all(tx).await?;
    for old in prior {
        let Some(other) = half(&old, billing)? else {
            continue;
        };
        if let Some(pair) = current.join(&other)? {
            if match_found.as_ref().is_some_and(|prior| prior != &pair) {
                return Err(Error::Conflict);
            }
            match_found = Some(pair);
        }
    }
    if let Some((payment, start, end)) = match_found {
        v.kind = Change::Paid;
        v.payment_id = Some(payment);
        v.period_start = start;
        v.period_end = end;
        // A late charge unlocks only its matched period. It does not undo a
        // cancellation or override a more recent subscription state.
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn split_pancake_charge_matches_only_the_signed_cycle_in_either_order() {
        let charge = json!({"id":"PAY_1","eventId":"PAY_1","eventType":"subscription.payment_succeeded",
            "timestamp":"2026-10-01T00:00:00Z","data":{"orderId":"ORD_1","periodNumber":2,"paymentId":"PAY_1"}});
        let mut period = json!({"id":"ORD_1","eventId":"ORD_1-renewed-2026-11-01","eventType":"subscription.renewed",
            "timestamp":"2026-10-01T00:15:00Z","data":{"orderId":"ORD_1","periodNumber":2,
                "billingPeriod":"monthly","currentPeriodStart":"2026-10-01","currentPeriodEnd":"2026-11-01"}});
        let parse = |v: &Value| half(v, "monthly").unwrap().unwrap();
        let a = parse(&charge);
        let b = parse(&period);
        assert_eq!(a.join(&b).unwrap(), b.join(&a).unwrap());
        assert_eq!(a.join(&b).unwrap().unwrap().0, "PAY_1");
        assert!(a.join(&a).unwrap().is_none());
        assert!(half(&period, "weekly").is_err());
        let original = key(&period, "ORD_1").unwrap();
        period["eventId"] = json!("ORD_1-renewed-2026-12-01");
        assert_ne!(original, key(&period, "ORD_1").unwrap());
        period["data"]["periodNumber"] = json!(3);
        assert!(a.join(&parse(&period)).unwrap().is_none());
        period["data"]["periodNumber"] = Value::Null;
        assert!(a.join(&parse(&period)).unwrap().is_none());
        period["timestamp"] = json!("2026-10-01T00:01:00Z");
        assert!(a.join(&parse(&period)).unwrap().is_some());
        period["data"]["orderId"] = json!("ORD_other");
        assert!(a.join(&parse(&period)).unwrap().is_none());
        period["data"]["periodNumber"] = json!("3");
        assert!(half(&period, "monthly").is_err());
    }
}
