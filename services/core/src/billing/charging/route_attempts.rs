//! Append-only transport evidence for one reservation and one frozen sale.
use super::*;

pub(super) const WALLET_ERROR_WAIVER: &str = "wallet-error-waiver:v1";

impl Charging {
    pub(crate) fn configure_wallet_error_waivers(&self, mut statuses: Vec<u16>) -> Result<()> {
        statuses.sort_unstable();
        if statuses.iter().any(|status| !matches!(*status, 429 | 503))
            || statuses.windows(2).any(|pair| pair[0] == pair[1])
        {
            return Err(Error::Invalid);
        }
        self.wallet_error_waivers
            .set(statuses)
            .map_err(|_| Error::Conflict)
    }

    fn waive_single_error(&self, charge: &Charge, failure: &crate::relay::AttemptFailure) -> bool {
        use crate::routing::{DeliveryState, FailureKind};
        let Some(status) = failure.http_status else {
            return false;
        };
        self.wallet_error_waivers
            .get()
            .is_some_and(|allowed| allowed.contains(&status))
            && matches!(
                (status, failure.failure.kind),
                (429, FailureKind::RateLimited) | (503, FailureKind::ServerError)
            )
            && matches!(
                failure.failure.delivery,
                DeliveryState::PossiblyAccepted | DeliveryState::ResponseStarted
            )
            && failure.response_sha256.is_some()
            && charge.source == Source::Wallet
            && charge.key_id.is_some()
            && charge.oauth_source.is_none()
            && charge.price.image.is_none()
            && charge.price.audio.is_none()
            && charge.price.tool.is_none()
            && charge.price.grounding.is_none()
            && charge.price.text_request.is_none()
            && charge.price.upstream_cost_group_ppm.is_none()
            && charge.usage == Usage::default()
            && charge.settled == 0
            && charge.refunded == 0
            && charge.reserved > 0
    }

    /// The final worker classifies delivery before recording zero consumption.
    /// A zero token count or bare HTTP status can never create this evidence.
    pub(crate) async fn record_no_acceptance(
        &self,
        id: &str,
        worker: &[u8; 32],
        route_id: &str,
        receipt: crate::billing::text_request_price::TextRequestUsage,
    ) -> Result<()> {
        if !receipt.valid() || receipt.completed_requests() != 0 {
            return Err(Error::Invalid);
        }
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        worker_matches(&stored, worker)?;
        let proof = contract::load(&mut tx, &stored.charge)
            .await?
            .ok_or(Error::Invalid)?;
        if !proof.contains_route(route_id) {
            return Err(Error::Conflict);
        }
        let detail = json!({"kind":"model_no_acceptance","receipt":receipt,"route_id":route_id,
            "price_sha256":contract::typed_digest(&stored.charge.price)?});
        let event_id = "model-no-acceptance:v1";
        let previous: Option<Value> = sqlx::query_scalar(
            "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id=$2",
        )
        .bind(id)
        .bind(event_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(previous) = previous {
            if previous != detail {
                return Err(Error::Conflict);
            }
            return commit(tx).await;
        }
        if !matches!(stored.charge.state.as_str(), "streaming" | "reconcile") {
            return Err(Error::WrongState);
        }
        event(&mut tx, id, event_id, detail).await?;
        commit(tx).await
    }
    pub(crate) async fn record_route_dispatch(
        &self,
        id: &str,
        worker: &[u8; 32],
        number: u8,
        route_id: &str,
        actual_group: &str,
        wire_sha256: &str,
    ) -> Result<()> {
        self.record_observed_dispatch(
            id,
            worker,
            number,
            route_id,
            actual_group,
            (wire_sha256, None),
        )
        .await
    }

    pub(crate) async fn record_observed_dispatch(
        &self,
        id: &str,
        worker: &[u8; 32],
        number: u8,
        route_id: &str,
        actual_group: &str,
        wire: (&str, Option<crate::relay::ClientProtocol>),
    ) -> Result<()> {
        let (wire_sha256, inbound) = wire;
        if !(1..=11).contains(&number) {
            return Err(Error::Invalid);
        }
        let mut detail = json!({"kind":"model_route_dispatch","number":number,
            "route_id":route_id,"actual_group":actual_group,"wire_sha256":wire_sha256});
        if let Some(client) = inbound {
            detail["inbound_protocol"] = json!(client);
        }
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        worker_matches(&stored, worker)?;
        let proof = contract::load(&mut tx, &stored.charge)
            .await?
            .ok_or(Error::Invalid)?;
        if !proof.permits_dispatch(route_id, wire_sha256) {
            return Err(Error::Conflict);
        }
        let event_id = format!("route-dispatch:{number}");
        let previous: Option<Value> = sqlx::query_scalar(
            "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id=$2",
        )
        .bind(id)
        .bind(&event_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(mut previous) = previous {
            // Historical workers did not observe ingress. Keep their immutable receipt.
            if previous.get("inbound_protocol").is_none() {
                detail.as_object_mut().unwrap().remove("inbound_protocol");
            } else if inbound.is_none()
                && let Some(object) = previous.as_object_mut()
            {
                object.remove("inbound_protocol");
            }
            if previous != detail {
                return Err(Error::Conflict);
            }
            return commit(tx).await;
        }
        if stored.charge.state != "streaming" {
            return Err(Error::WrongState);
        }
        if number > 1 {
            let previous: Value = sqlx::query_scalar(
                "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id=$2",
            )
            .bind(id)
            .bind(format!("route-failure:{}", number - 1))
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::Conflict)?;
            let failure: crate::relay::AttemptFailure =
                serde_json::from_value(previous["failure"].clone()).map_err(|_| Error::Invalid)?;
            if !matches!(
                failure.failure.delivery,
                crate::routing::DeliveryState::NotSent | crate::routing::DeliveryState::Rejected
            ) {
                return Err(Error::Invalid);
            }
        }
        event(&mut tx, id, &event_id, detail).await?;
        commit(tx).await
    }

    pub(crate) async fn record_route_failure(
        &self,
        id: &str,
        worker: &[u8; 32],
        number: u8,
        route_id: &str,
        failure: &crate::relay::AttemptFailure,
        reviewed: bool,
    ) -> Result<()> {
        if !(1..=11).contains(&number)
            || (failure.failure.delivery == crate::routing::DeliveryState::Rejected
                && (failure.http_status.is_none() || failure.response_sha256.is_none()))
        {
            return Err(Error::Invalid);
        }
        let detail = json!({"kind":"model_route_failure","number":number,"route_id":route_id,"failure":failure});
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        worker_matches(&stored, worker)?;
        let dispatch: Value = sqlx::query_scalar(
            "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id=$2",
        )
        .bind(id)
        .bind(format!("route-dispatch:{number}"))
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Conflict)?;
        if dispatch["route_id"].as_str() != Some(route_id) {
            return Err(Error::Conflict);
        }
        let event_id = format!("route-failure:{number}");
        let previous: Option<Value> = sqlx::query_scalar(
            "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id=$2",
        )
        .bind(id)
        .bind(&event_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(previous) = previous {
            if previous != detail {
                return Err(Error::Conflict);
            }
            return commit(tx).await;
        }
        if stored.charge.state != "streaming" {
            return Err(Error::WrongState);
        }
        event(&mut tx, id, &event_id, detail).await?;
        // Record the site waiver and close the actual hold in the same transaction
        // as the failure. A crash after this commit cannot strand the reservation.
        if !reviewed && number == 1 && self.waive_single_error(&stored.charge, failure) {
            let charge = stored.charge;
            live(&charge, now(&mut tx).await?)?;
            let proof = contract::load(&mut tx, &charge)
                .await?
                .ok_or(Error::Invalid)?;
            let wire = dispatch["wire_sha256"].as_str().ok_or(Error::Conflict)?;
            if !proof.permits_dispatch(route_id, wire) {
                return Err(Error::Conflict);
            }
            // The dispatch worker only supplies an unreviewed digest before its
            // first output checkpoint. Reject any other charging evidence here.
            let clean: bool = sqlx::query_scalar(
                "SELECT NOT EXISTS (SELECT FROM core_charging.usage_events WHERE request_id=$1
                   AND event_id NOT IN ('start', 'reservation-contract:v1', 'reservation-admission:v1',
                      'wallet-initial-hold:v1', 'route-dispatch:1', 'route-failure:1'))"
            ).bind(id).fetch_one(&mut *tx).await?;
            if clean {
                let usage = Usage::default();
                proof.check_usage(&charge, usage)?;
                if charge.price.cost(usage)? != 0 {
                    return Err(Error::Conflict);
                }
                // This is a customer waiver. No provider usage or rejection receipt
                // is inferred and the original possibly_accepted evidence survives.
                self.post_settlement(
                    &mut tx,
                    charge,
                    usage,
                    Outcome::Failed,
                    Some(WALLET_ERROR_WAIVER),
                    0,
                )
                .await?;
            }
        }
        commit(tx).await
    }
}
