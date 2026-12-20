#[path = "assistant.rs"]
mod assistant;
mod audio;
#[path = "cache_evidence.rs"]
mod cache_evidence;
#[path = "image.rs"]
mod image;
#[path = "model_unknown.rs"]
mod model_unknown;
#[path = "operator_reconcile.rs"]
pub(super) mod operator_reconcile;
#[path = "operator_writeoff.rs"]
pub(super) mod operator_writeoff;
#[path = "route_attempts.rs"]
mod route_attempts;
use super::{
    authority,
    contract::{self, PreparedReservation, ReservationContract},
    limits,
    types::*,
};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction, postgres::PgRow};
use std::{
    net::IpAddr,
    sync::{
        Arc,
        atomic::{AtomicU16, Ordering},
    },
};
use subtle::ConstantTimeEq;

#[derive(Clone)]
pub struct Charging {
    pool: PgPool,
    ledger: Arc<dyn Ledger>,
    wallet_initial_hold_bps: Arc<AtomicU16>,
    wallet_error_waivers: Arc<std::sync::OnceLock<Vec<u16>>>,
}
pub(crate) const WALLET_INITIAL_HOLD_EVENT: &str = "wallet-initial-hold:v1";
const FULL_WALLET_HOLD_BPS: u16 = 10_000;

fn wallet_hold_amount(maximum: i64, bps: u16) -> i64 {
    // A nonzero quote always holds at least one unit. Using i128 keeps the
    // calculation exact even at the largest supported credit amount.
    ((i128::from(maximum) * i128::from(bps) + 9_999) / 10_000) as i64
}
struct Stored {
    charge: Charge,
    worker: Vec<u8>,
    spec: Vec<u8>,
}
fn json<T: Serialize>(value: &T) -> Result<Value> {
    serde_json::to_value(value).map_err(|_| Error::Invalid)
}
fn hash<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    Ok(Sha256::digest(serde_json::to_vec(value).map_err(|_| Error::Invalid)?).to_vec())
}
fn admission_spec(
    request: &Request,
    basis: Option<ReservationBasis>,
    trusted: bool,
) -> Result<Vec<u8>> {
    if trusted {
        hash(&(
            "core-charging-trust-admission-v1",
            request,
            basis.ok_or(Error::Conflict)?,
        ))
    } else {
        hash(request)
    }
}
// @context-fold begin prepared-admission-spec
fn prepared_admission_spec(
    request: &Request,
    basis: Option<ReservationBasis>,
    trusted: bool,
    prepared: Option<&PreparedReservation>,
) -> Result<Vec<u8>> {
    let Some(prepared) = prepared else {
        return admission_spec(request, basis, trusted);
    };
    let basis = basis.ok_or(Error::Conflict)?;
    prepared.verify_request(request, basis)?;
    hash(&(
        "core-charging-prepared-admission-v1",
        request,
        basis,
        prepared.digest(),
        trusted,
    ))
}
// @context-fold end prepared-admission-spec

// Metadata only, inside the caller's existing successful funding transaction.
// Preserve PostgreSQL whole-transaction retry semantics without replaying money.
async fn record_channel_charge(c: &mut PgConnection, charge: &Charge) -> Result<()> {
    use crate::usage::channel_projection::{ProjectionError, record_charge};
    record_charge(c, charge).await.map_err(|error| match error {
        ProjectionError::Database(error) => Error::from(error),
        ProjectionError::Charging(error) => error,
        ProjectionError::InvalidReceipt => Error::Storage,
    })
}
#[cfg(test)]
mod trust_admission_tests {
    use super::*;
    fn request() -> Request {
        Request {
            id: "trust-request".into(),
            fingerprint: [1; 32],
            price: Price {
                rounding: None,
                tool: None,
                text_request: None,
                audio: None,
                grounding: None,

                user_trust: None,
                image: None,
                upstream_cost_group_ppm: None,
                tiered: None,
                version: "v1".into(),
                model: "model".into(),
                group: "default".into(),
                input_per_million: 10_000,
                cached_per_million: 0,
                output_per_million: 20_000,
            },
            reserve: 2,
            lease_seconds: 60,
            maximum_seconds: 60,
        }
    }
    #[test]
    fn trusted_spec_binds_original_bounds_and_cannot_downgrade_to_legacy() {
        let request = request();
        let basis = Some(ReservationBasis::Tokens {
            input: 101,
            output: 0,
        });
        let legacy = hash(&request).unwrap();
        assert_eq!(admission_spec(&request, basis, false).unwrap(), legacy);
        let trusted = admission_spec(&request, basis, true).unwrap();
        assert_ne!(trusted, legacy);
        assert_ne!(
            trusted,
            admission_spec(
                &request,
                Some(ReservationBasis::Tokens {
                    input: 102,
                    output: 0
                }),
                true
            )
            .unwrap()
        );
        assert_eq!(admission_spec(&request, None, true), Err(Error::Conflict));
        assert_eq!(admission_spec(&request, basis, true).unwrap(), trusted);
    }
}
// The host derives activity from measured usage, independently of price or
// response status. Request/client/Go input cannot supply this decision.
fn counted_api_activity(usage: Usage) -> bool {
    usage.valid()
        && (usage.input > 0
            || usage.cached > 0
            || usage.output > 0
            || usage.cache_creation.is_some_and(|v| v.total > 0)
            || usage.audio.is_some_and(|v| {
                v.counts.text_input > 0
                    || v.counts.text_output > 0
                    || v.counts.audio_input > 0
                    || v.counts.audio_output > 0
            })
            || usage.image.is_some_and(|v| v.output_images > 0)
            || usage.tool.is_some_and(|v| v.successful_requests > 0)
            || usage
                .text_request
                .is_some_and(|v| v.completed_requests() > 0)
            || usage.upstream_cost_atto_usd.is_some_and(|v| v > 0))
}

#[cfg(test)]
mod activity_tests {
    use super::*;

    #[test]
    fn activity_uses_measured_work_including_free_and_partial_usage() {
        // Neither a zero price nor Completed/Failed/Cancelled changes usage.
        for usage in [
            Usage {
                input: 1,
                ..Usage::default()
            },
            Usage {
                output: 1,
                ..Usage::default()
            },
            Usage {
                input: 1,
                cached: 1,
                ..Usage::default()
            },
            Usage {
                input: 1,
                cache_creation: Some(CacheCreationUsage {
                    twelve_hour: None,
                    total: 1,
                    five_minute: None,
                    one_hour: None,
                    cache_creation_mode: None,
                    reported_total: None,
                }),
                ..Usage::default()
            },
            Usage {
                upstream_cost_atto_usd: Some(1),
                ..Usage::default()
            },
            Usage {
                image: Some(crate::billing::image_price::ImageUsage {
                    output_images: 1,
                    provider_receipt_sha256: [1; 32],
                    native_tokens: None,
                }),
                ..Usage::default()
            },
        ] {
            assert!(counted_api_activity(usage));
        }
    }

    #[test]
    fn zero_or_invalid_usage_does_not_fabricate_activity() {
        for usage in [
            Usage::default(),
            Usage {
                upstream_cost_atto_usd: Some(0),
                ..Usage::default()
            },
            Usage {
                input: -1,
                output: 1,
                ..Usage::default()
            },
        ] {
            assert!(!counted_api_activity(usage));
        }
    }
}
fn decode(row: PgRow) -> Result<Stored> {
    let source = match row.try_get::<Option<i64>, _>("source_subscription_id")? {
        None => Source::Wallet,
        Some(id) => Source::Subscription {
            id,
            start: row.try_get("source_start")?,
            end: row.try_get("source_end")?,
        },
    };
    let stored = Stored {
        worker: row.try_get("worker_digest")?,
        spec: row.try_get("spec_digest")?,
        charge: Charge {
            id: row.try_get("id")?,
            actor_user_id: row.try_get("actor_user_id")?,
            key_id: row.try_get("key_id")?,
            oauth_source: row
                .try_get::<Option<Value>, _>("oauth_source")?
                .map(serde_json::from_value)
                .transpose()
                .map_err(|_| Error::Storage)?,
            owner_account_id: row.try_get("owner_account_id")?,
            payer_account_id: row.try_get("payer_account_id")?,
            price: serde_json::from_value(row.try_get("price")?).map_err(|_| Error::Storage)?,
            source,
            authorized_at: row.try_get("authorized_at")?,
            lease_until: row.try_get("lease_until")?,
            hard_deadline: row.try_get("hard_deadline")?,
            state: row.try_get("state")?,
            reserved: row.try_get("reserved")?,
            usage: audio::restore_usage(
                Usage {
                    tool: None,
                    text_request: None,
                    audio: None,
                    grounding: None,

                    image: row
                        .try_get::<Option<Value>, _>("image_usage")?
                        .map(serde_json::from_value)
                        .transpose()
                        .map_err(|_| Error::Storage)?,
                    upstream_cost_atto_usd: row
                        .try_get::<Option<String>, _>("upstream_cost_atto_usd")?
                        .map(|v| v.parse::<u128>().map_err(|_| Error::Storage))
                        .transpose()?,
                    cache_creation: None,
                    input: row.try_get("input_tokens")?,
                    cached: row.try_get("cached_tokens")?,
                    output: row.try_get("output_tokens")?,
                },
                row.try_get("usage_evidence")?,
            )?,
            settled: row.try_get("settled")?,
            refunded: row.try_get("refunded")?,
            revision: row.try_get("revision")?,
            outcome: row.try_get("outcome")?,
        },
    };
    audio::validate_loaded(&stored.charge, &row)?;
    stored
        .charge
        .price
        .validate_actor(stored.charge.actor_user_id)
        .map_err(|_| Error::Storage)?;
    if stored.charge.state == "settled"
        && (stored.charge.price.text_request.is_some()
            != stored.charge.usage.text_request.is_some()
            || stored.charge.price.tool.is_some() != stored.charge.usage.tool.is_some()
            || stored.charge.price.grounding.is_some() != stored.charge.usage.grounding.is_some())
    {
        return Err(Error::Storage);
    }
    let cache_tariff = stored
        .charge
        .price
        .tiered
        .as_ref()
        .map(|t| t.tariff.compile().map(|t| t.requires_cache_creation()))
        .transpose()
        .map_err(|_| Error::Storage)?
        .unwrap_or(false);
    if cache_tariff
        && (stored.charge.usage.input != 0
            || stored.charge.usage.cached != 0
            || stored.charge.usage.output != 0
            || (stored.charge.state == "settled"
                && stored.charge.outcome.as_deref() == Some("completed")))
        && stored.charge.usage.cache_creation.is_none()
    {
        return Err(Error::Storage);
    }
    if let Some(tariff) = &stored.charge.price.tiered {
        if stored
            .charge
            .usage
            .cache_creation
            .is_some_and(|usage| usage.cache_creation_mode != tariff.cache_creation_mode)
        {
            return Err(Error::Storage);
        }
        if tariff.cache_creation_mode.is_some() || tariff.tariff.revision == 4 {
            let provenance: Option<Value> = row.try_get("pricing_contract")?;
            let legacy_expression = stored.charge.source == Source::Wallet
                && provenance.as_ref().is_some_and(|proof| {
                    proof["legacy_precharge"]["policy"] == "cc52_tiered_wallet_v1"
                });
            if legacy_expression && stored.charge.usage != Usage::default() {
                let proof = contract::read_attribution(
                    provenance,
                    row.try_get("pricing_admission")?,
                    &stored.charge.price,
                    &row.try_get::<Vec<u8>, _>("fingerprint")?,
                    &stored.spec,
                )?
                .ok_or(Error::Storage)?;
                let observation: Value = row
                    .try_get::<Option<Value>, _>("pricing_observation")?
                    .ok_or(Error::Storage)?;
                let observed: crate::relay::Usage =
                    serde_json::from_value(observation["raw_usage"].clone())
                        .map_err(|_| Error::Storage)?;
                contract::terminal_cost(
                    &stored.charge.price,
                    stored.charge.source,
                    Some(&proof),
                    stored.charge.usage,
                    Some(&observed),
                )
                .map_err(|_| Error::Storage)?;
            } else {
                stored
                    .charge
                    .price
                    .cost(stored.charge.usage)
                    .map_err(|_| Error::Storage)?;
            }
        }
    }
    match (&stored.charge.key_id, &stored.charge.oauth_source) {
        (Some(key), None) if *key > 0 => (),
        (None, Some(source))
            if source.user_id == stored.charge.actor_user_id
                && source.personal_account_id == stored.charge.owner_account_id
                && source.personal_account_id == stored.charge.payer_account_id =>
        {
            source.validate_stored().map_err(|_| Error::Storage)?
        }
        (None, None)
            if row
                .try_get::<Option<String>, _>("assistant_grant_id")?
                .is_some()
                && (stored.charge.owner_account_id == stored.charge.payer_account_id
                    || row.try_get::<Option<i64>, _>("assistant_sponsor_account_id")?
                        == Some(stored.charge.payer_account_id)) => {}
        (None, None)
            if row
                .try_get::<Option<String>, _>("image_operation_id")?
                .is_some()
                && stored.charge.price.image.is_some()
                && stored.charge.owner_account_id == stored.charge.payer_account_id => {}
        _ => return Err(Error::Storage),
    }
    Ok(stored)
}
async fn now(c: &mut PgConnection) -> Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(c)
            .await?,
    )
}
async fn lock(c: &mut PgConnection, id: &str) -> Result<()> {
    if !valid_id(id) {
        return Err(Error::Invalid);
    }
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('core_charging:' || $1,0))")
        .bind(id)
        .execute(c)
        .await?;
    Ok(())
}
async fn select_stored(c: &mut PgConnection, id: &str, for_update: bool) -> Result<Option<Stored>> {
    let mut statement = String::from(
        "SELECT r.*, \
         (SELECT pc.detail FROM core_charging.usage_events pc WHERE pc.request_id=r.id AND pc.event_id='reservation-contract:v1') AS pricing_contract, \
         (SELECT pa.detail FROM core_charging.usage_events pa WHERE pa.request_id=r.id AND pa.event_id='reservation-admission:v1') AS pricing_admission, \
         (SELECT po.detail FROM core_charging.usage_events po WHERE po.request_id=r.id AND po.event_id='provider-observation:terminal') AS pricing_observation, \
         (SELECT max((e.detail #>> '{usage,upstream_cost_atto_usd}')::numeric)::text \
          FROM core_charging.usage_events e WHERE e.request_id=r.id) AS upstream_cost_atto_usd, \
         (SELECT jsonb_agg(jsonb_build_object('event_id',e.event_id,'usage',e.detail->'usage')) \
          FROM core_charging.usage_events e WHERE e.request_id=r.id \
          AND (e.event_id='final' OR e.event_id LIKE 'usage:%')) AS usage_evidence \
         , (SELECT e.detail FROM core_charging.usage_events e WHERE e.request_id=r.id AND e.event_id='audio-terminal:v1') AS audio_terminal \
         , (SELECT e.detail FROM core_charging.usage_events e WHERE e.request_id=r.id AND e.event_id='route-dispatch:1') AS audio_dispatch \
         FROM core_charging.requests r WHERE r.id=$1",
    );
    if for_update {
        statement.push_str(" FOR UPDATE");
    }
    sqlx::query(sqlx::AssertSqlSafe::<&str>(&statement))
        .bind(id)
        .fetch_optional(c)
        .await?
        .map(decode)
        .transpose()
}
async fn load(c: &mut PgConnection, id: &str) -> Result<Stored> {
    select_stored(c, id, true).await?.ok_or(Error::NotFound)
}
fn worker_matches(stored: &Stored, worker: &[u8; 32]) -> Result<()> {
    if stored
        .worker
        .ct_eq(&authority::worker_digest(worker)?)
        .unwrap_u8()
        == 1
    {
        Ok(())
    } else {
        Err(Error::StaleWorker)
    }
}
fn live(charge: &Charge, at: i64) -> Result<()> {
    if at >= charge.lease_until || at >= charge.hard_deadline {
        Err(Error::StaleWorker)
    } else {
        Ok(())
    }
}
async fn commit(tx: Transaction<'_, Postgres>) -> Result<()> {
    tx.commit().await.map_err(|error| {
        match error.as_database_error().and_then(|e| e.code()).as_deref() {
            Some("40001" | "40P01") => Error::Retry,
            _ => Error::CommitUnknown,
        }
    })
}
fn command(charge: &Charge, tag: &str, change: Change) -> Result<LedgerCommand> {
    let operation_id = crate::hex_codec::encode(hash(&("core-charging-v1", &charge.id, tag))?);
    Ok(LedgerCommand {
        operation_id,
        request_id: charge.id.clone(),
        actor_user_id: charge.actor_user_id,
        key_id: charge.key_id,
        oauth_source: charge.oauth_source.clone(),
        owner_account_id: charge.owner_account_id,
        payer_account_id: charge.payer_account_id,
        price_version: charge.price.version.clone(),
        source: charge.source,
        change,
    })
}
async fn event(c: &mut PgConnection, id: &str, event_id: &str, detail: Value) -> Result<()> {
    sqlx::query(
        "INSERT INTO core_charging.usage_events(request_id,event_id,detail) VALUES ($1,$2,$3)",
    )
    .bind(id)
    .bind(event_id)
    .bind(detail)
    .execute(c)
    .await?;
    Ok(())
}

impl Charging {
    /// No default ledger. Supplying a test double never enables production.
    pub fn new(pool: PgPool, ledger: Arc<dyn Ledger>) -> Self {
        Self {
            pool,
            ledger,
            wallet_initial_hold_bps: Arc::new(AtomicU16::new(FULL_WALLET_HOLD_BPS)),
            wallet_error_waivers: Arc::default(),
        }
    }

    pub(crate) fn configure_wallet_initial_hold(&self, bps: u16) -> Result<()> {
        if !(1..=FULL_WALLET_HOLD_BPS).contains(&bps) {
            return Err(Error::Invalid);
        }
        self.wallet_initial_hold_bps.store(bps, Ordering::Relaxed);
        Ok(())
    }
    /// Authenticate the preparation without changing configured prices.
    /// Admission reauthenticates inside its SERIALIZABLE funding transaction.
    pub(crate) async fn authorize_legacy_precharge(
        &self,
        secret: &str,
        peer: Option<IpAddr>,
        issuer: Option<&crate::identity::grants::LmmIssuer>,
        price: &Price,
    ) -> Result<()> {
        price.validate()?;
        let mut tx = self.begin().await?;
        if let Some(issuer) = issuer {
            issuer
                .authorize_model_in_transaction(
                    &mut tx,
                    secret,
                    Some(&price.model),
                    Some(&price.group),
                )
                .await
                .map_err(authority::identity_error)?;
        } else {
            let actor = authority::authenticate(&mut tx, secret).await?;
            if actor.kind != "api_key" {
                return Err(Error::Forbidden);
            }
            authority::model_policy(&mut tx, secret, price, peer).await?;
        }
        commit(tx).await
    }
    async fn begin(&self) -> Result<Transaction<'_, Postgres>> {
        let mut tx = self.pool.begin().await?;
        for statement in [
            "SET TRANSACTION ISOLATION LEVEL SERIALIZABLE",
            "SET LOCAL synchronous_commit=on",
            "SET LOCAL lock_timeout='2s'",
            "SET LOCAL statement_timeout='5s'",
            "SET LOCAL idle_in_transaction_session_timeout='10s'",
        ] {
            sqlx::query(statement).execute(&mut *tx).await?;
        }
        Ok(tx)
    }
    /// Stable ID + full request fingerprint + immutable price + worker token.
    /// The worker token must be 32 random bytes created by the Rust gateway.
    /// Candidate funding is completely authenticated BEFORE attempting a hold.
    pub async fn reserve(
        &self,
        secret: &str,
        request: &Request,
        worker: &[u8; 32],
    ) -> Result<Charge> {
        self.reserve_with_context(secret, request, worker, None)
            .await
    }
    /// The host supplies the trusted network peer. Missing peer information
    /// fails closed for keys with IP restrictions.
    pub async fn reserve_with_context(
        &self,
        secret: &str,
        request: &Request,
        worker: &[u8; 32],
        peer: Option<IpAddr>,
    ) -> Result<Charge> {
        self.reserve_authorized(secret, request, worker, peer, None, None, None)
            .await
    }
    /// A real scoped OAuth access token, not a submitted DTO or a native key.
    pub async fn reserve_oauth_with_context(
        &self,
        issuer: &crate::identity::grants::LmmIssuer,
        secret: &str,
        request: &Request,
        worker: &[u8; 32],
        peer: Option<IpAddr>,
    ) -> Result<Charge> {
        self.reserve_authorized(secret, request, worker, peer, Some(issuer), None, None)
            .await
    }
    #[cfg(test)]
    pub(crate) async fn reserve_model_with_context(
        &self,
        secret: &str,
        request: &Request,
        worker: &[u8; 32],
        peer: Option<IpAddr>,
        basis: ReservationBasis,
    ) -> Result<Charge> {
        self.reserve_authorized(secret, request, worker, peer, None, Some(basis), None)
            .await
    }
    /// Gateway-only prepared admission; both key and OAuth paths share the same transaction.
    #[expect(
        clippy::too_many_arguments,
        reason = "Keep the existing authority context and immutable financial evidence explicit"
    )]
    pub(crate) async fn reserve_prepared_model_with_context(
        &self,
        secret: &str,
        request: &Request,
        worker: &[u8; 32],
        peer: Option<IpAddr>,
        issuer: Option<&crate::identity::grants::LmmIssuer>,
        basis: ReservationBasis,
        prepared: &PreparedReservation,
    ) -> Result<Charge> {
        // @context-fold begin prepared-model-admission
        prepared.verify_request(request, basis)?;
        self.reserve_authorized(
            secret,
            request,
            worker,
            peer,
            issuer,
            Some(basis),
            Some(prepared),
        )
        .await
        // @context-fold end prepared-model-admission
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "One transaction owns authorization, reservation basis and optional durable proof"
    )]
    async fn reserve_authorized(
        &self,
        secret: &str,
        request: &Request,
        worker: &[u8; 32],
        peer: Option<IpAddr>,
        issuer: Option<&crate::identity::grants::LmmIssuer>,
        basis: Option<ReservationBasis>,
        prepared: Option<&PreparedReservation>,
    ) -> Result<Charge> {
        request.validate()?;
        if request.price.audio.is_some() && prepared.is_none() {
            return Err(Error::Invalid);
        }
        // A deserialized persisted snapshot is not fresh admission authority.
        if request.price.user_trust.is_some() {
            return Err(Error::Invalid);
        }
        let worker_digest = authority::worker_digest(worker)?;
        let mut tx = self.begin().await?;
        lock(&mut tx, &request.id).await?;
        let (user, key, owner, oauth, native) = if let Some(issuer) = issuer {
            let source = issuer
                .authorize_model_in_transaction(
                    &mut tx,
                    secret,
                    Some(&request.price.model),
                    Some(&request.price.group),
                )
                .await
                .map_err(authority::identity_error)?;
            (
                source.user_id,
                None,
                source.personal_account_id,
                Some(source),
                None,
            )
        } else {
            let actor = authority::authenticate(&mut tx, secret).await?;
            if actor.kind != "api_key" {
                return Err(Error::Forbidden);
            }
            authority::model_policy(&mut tx, secret, &request.price, peer).await?;
            (actor.user, Some(actor.key), actor.owner, None, Some(actor))
        };
        if let Some(stored) = select_stored(&mut tx, &request.id, true).await? {
            worker_matches(&stored, worker)?;
            let spec = prepared_admission_spec(
                request,
                basis,
                stored.charge.price.user_trust.is_some(),
                prepared,
            )?;
            if stored.charge.actor_user_id != user
                || stored.charge.key_id != key
                || stored.charge.owner_account_id != owner
                || stored.charge.oauth_source != oauth
                || stored.spec != spec
            {
                return Err(Error::Conflict);
            }
            if let Some(proof) = prepared {
                let contract = contract::load(&mut tx, &stored.charge)
                    .await?
                    .ok_or(Error::Conflict)?;
                if contract != proof.freeze(&stored.charge, &contract::hex_digest(&spec))? {
                    return Err(Error::Conflict);
                }
            }
            commit(tx).await?;
            return Ok(stored.charge);
        }
        let spec = prepared_admission_spec(request, basis, false, prepared)?;
        if let Some(basis) = basis
            && request.reserve != request.price.reservation_ceiling(basis)?
        {
            return Err(Error::Invalid);
        }
        if let Some(legacy) = prepared.and_then(PreparedReservation::legacy_precharge) {
            legacy.verify_trust(request.price.user_trust.as_ref())?;
            if legacy.derives_native_reservation() && legacy.max_billable() != request.reserve {
                return Err(Error::Conflict);
            }
        }
        // Existing exact operation receipts above remain safely replayable.
        // Only a NEW reservation is excluded by the current abuse mark.
        authority::reject_new_model(&mut tx, user).await?;
        let payers = match (&native, &oauth) {
            (Some(actor), None) => authority::funding(&mut tx, actor).await?,
            (None, Some(source)) => vec![authority::oauth_payer(&mut tx, source).await?],
            _ => return Err(Error::Storage),
        };
        let at = now(&mut tx).await?;
        let mut last_error = Error::NoFunds;
        for payer in payers {
            for source in limits::sources(&payer)? {
                let mut candidate_request = request.clone();
                if source == Source::Wallet
                    && let Some(legacy) = prepared.and_then(PreparedReservation::legacy_precharge)
                {
                    candidate_request.reserve = legacy.estimated_hold();
                }
                let request = &candidate_request;
                sqlx::query("SAVEPOINT funding_candidate")
                    .execute(&mut *tx)
                    .await?;
                let (sub, start, end) = match source {
                    Source::Wallet => (None, None, None),
                    Source::Subscription { id, start, end } => (Some(id), Some(start), Some(end)),
                };
                sqlx::query(
                    "INSERT INTO core_charging.requests(id,actor_user_id,key_id,owner_account_id,payer_account_id, \
                     oauth_source,fingerprint,worker_digest,spec_digest,price,source_subscription_id,source_start,source_end, \
                     authorized_at,lease_until,hard_deadline,state,reserved) \
                     VALUES ($1,$2,$3,$4,$5,$17,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,'reserved',$16)",
                )
                .bind(&request.id).bind(user).bind(key).bind(owner).bind(payer.id)
                .bind(request.fingerprint.to_vec()).bind(&worker_digest).bind(&spec).bind(json(&request.price)?)
                .bind(sub).bind(start).bind(end).bind(at).bind(at + request.lease_seconds)
                .bind(at + request.maximum_seconds).bind(request.reserve).bind(oauth.as_ref().map(json).transpose()?).execute(&mut *tx).await
                .map_err(|error| {
                    // Waiting for the request advisory lock does not refresh a
                    // SERIALIZABLE snapshot. A concurrent identical ID may have
                    // committed after our snapshot, so this one prechecked PK
                    // collision needs a fresh whole transaction. The replay
                    // path then checks the complete specification and worker.
                    let database = error.as_database_error();
                    if database.is_some_and(|e| e.code().as_deref() == Some("23505")
                        && e.constraint() == Some("requests_pkey")) {
                        Error::Retry
                    } else {
                        Error::from(error)
                    }
                })?;
                let charge = load(&mut tx, &request.id).await?.charge;
                if let Some(proof) = prepared {
                    contract::insert(&mut tx, &charge, &contract::hex_digest(&spec), proof).await?;
                }
                let attempt = self.hold(&mut tx, &charge, at).await;
                match attempt {
                    Ok(()) => {
                        sqlx::query("RELEASE SAVEPOINT funding_candidate")
                            .execute(&mut *tx)
                            .await?;
                        commit(tx).await?;
                        return Ok(charge);
                    }
                    Err(error @ (Error::NoFunds | Error::BudgetExceeded)) => {
                        last_error = error;
                        sqlx::query("ROLLBACK TO SAVEPOINT funding_candidate")
                            .execute(&mut *tx)
                            .await?;
                        sqlx::query("RELEASE SAVEPOINT funding_candidate")
                            .execute(&mut *tx)
                            .await?;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        Err(last_error)
    }
    async fn hold(&self, c: &mut PgConnection, charge: &Charge, at: i64) -> Result<()> {
        contract::channel_identity::reserve(c, charge).await?;
        limits::budgets(c, charge, charge.reserved).await?;
        limits::entitlement(c, charge, charge.reserved, at).await?;
        let bps = self.wallet_initial_hold_bps.load(Ordering::Relaxed);
        let total =
            if charge.source == Source::Wallet
                && charge.state == "reserved"
                && charge.revision == 1
                && bps < FULL_WALLET_HOLD_BPS
            {
                let total = wallet_hold_amount(charge.reserved, bps);
                event(c, &charge.id, WALLET_INITIAL_HOLD_EVENT,
                json!({"kind":WALLET_INITIAL_HOLD_EVENT,"basis_points":bps,"initial_credits":total,
                    "authorized_credits":charge.reserved})).await?;
                total
            } else {
                charge.reserved
            };
        self.ledger
            .apply(
                c,
                command(
                    charge,
                    &format!("reserve:{total}"),
                    Change::Reserve { total },
                )?,
            )
            .await?;
        record_channel_charge(c, charge).await
    }
    /// Returns true ONLY for the first durable reserved -> streaming transition.
    /// On false or CommitUnknown, do not dispatch upstream again. A provider
    /// request ID / status check is required to resolve an ambiguous dispatch.
    pub async fn start(&self, id: &str, worker: &[u8; 32]) -> Result<bool> {
        self.start_authorized(id, worker, None, None).await
    }
    pub async fn start_oauth(
        &self,
        issuer: &crate::identity::grants::LmmIssuer,
        id: &str,
        worker: &[u8; 32],
    ) -> Result<bool> {
        self.start_authorized(id, worker, Some(issuer), None).await
    }
    pub(crate) async fn start_model_authorized(
        &self,
        id: &str,
        worker: &[u8; 32],
        secret: &str,
        peer: Option<std::net::IpAddr>,
    ) -> Result<bool> {
        self.start_authorized(id, worker, None, Some((secret, peer)))
            .await
    }
    async fn start_authorized(
        &self,
        id: &str,
        worker: &[u8; 32],
        issuer: Option<&crate::identity::grants::LmmIssuer>,
        native: Option<(&str, Option<std::net::IpAddr>)>,
    ) -> Result<bool> {
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        worker_matches(&stored, worker)?;
        live(&stored.charge, now(&mut tx).await?)?;
        // An admitted prepared request cannot dispatch after either immutable
        // contract record is missing or corrupt. Legacy requests have neither.
        contract::load(&mut tx, &stored.charge).await?;
        if stored.charge.state == "streaming" {
            commit(tx).await?;
            return Ok(false);
        }
        if stored.charge.state != "reserved" {
            return Err(Error::WrongState);
        }
        match (&stored.charge.oauth_source, issuer) {
            (Some(source), Some(issuer)) => {
                issuer
                    .recheck_model_source(
                        &mut tx,
                        source,
                        &stored.charge.price.model,
                        &stored.charge.price.group,
                    )
                    .await
                    .map_err(authority::identity_error)?;
                authority::reject_new_model(&mut tx, source.user_id).await?;
            }
            (None, None) if stored.charge.key_id.is_some() => {
                if let Some((secret, peer)) = native {
                    let actor = crate::identity::authorize_model_request_in_transaction(
                        &mut tx,
                        secret,
                        &stored.charge.price.model,
                        peer,
                        &stored.charge.price.group,
                    )
                    .await
                    .map_err(authority::identity_error)?;
                    if Some(actor.credential_id) != stored.charge.key_id
                        || actor.user_id != stored.charge.actor_user_id
                    {
                        return Err(Error::Forbidden);
                    }
                }
            }
            _ => return Err(Error::Forbidden),
        }
        sqlx::query(
            "UPDATE core_charging.requests SET state='streaming',revision=revision+1 WHERE id=$1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        event(
            &mut tx,
            id,
            "start",
            json!({"kind":"upstream_dispatch_claim"}),
        )
        .await?;
        commit(tx).await?;
        Ok(true)
    }
    /// Extension keeps the original payer, price, subscription cycle and budget
    /// attribution time. It rechecks current key/team authority. No source switch.
    pub async fn increase(
        &self,
        secret: &str,
        id: &str,
        worker: &[u8; 32],
        total: i64,
    ) -> Result<Charge> {
        self.increase_with_context(secret, id, worker, total, None)
            .await
    }
    pub async fn increase_with_context(
        &self,
        secret: &str,
        id: &str,
        worker: &[u8; 32],
        total: i64,
        peer: Option<IpAddr>,
    ) -> Result<Charge> {
        self.increase_authorized(secret, id, worker, total, peer, None)
            .await
    }
    pub async fn increase_oauth_with_context(
        &self,
        issuer: &crate::identity::grants::LmmIssuer,
        secret: &str,
        id: &str,
        worker: &[u8; 32],
        total: i64,
        peer: Option<IpAddr>,
    ) -> Result<Charge> {
        self.increase_authorized(secret, id, worker, total, peer, Some(issuer))
            .await
    }
    async fn increase_authorized(
        &self,
        secret: &str,
        id: &str,
        worker: &[u8; 32],
        total: i64,
        peer: Option<IpAddr>,
        issuer: Option<&crate::identity::grants::LmmIssuer>,
    ) -> Result<Charge> {
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        worker_matches(&stored, worker)?;
        live(&stored.charge, now(&mut tx).await?)?;
        if !matches!(stored.charge.state.as_str(), "reserved" | "streaming") {
            return Err(Error::WrongState);
        }
        let charge = self
            .increase_in_transaction(&mut tx, stored.charge, secret, total, peer, issuer)
            .await?;
        commit(tx).await?;
        Ok(charge)
    }

    async fn increase_in_transaction(
        &self,
        c: &mut PgConnection,
        old: Charge,
        secret: &str,
        total: i64,
        peer: Option<IpAddr>,
        issuer: Option<&crate::identity::grants::LmmIssuer>,
    ) -> Result<Charge> {
        if let Some(proof) = contract::load(c, &old).await?
            && old.source == Source::Wallet
            && proof.legacy_precharge().is_some()
            && total > old.reserved
        {
            return Err(Error::NeedReservation);
        }
        let id = &old.id;
        let at = now(c).await?;
        match (&old.oauth_source, issuer) {
            (Some(original), Some(issuer)) => {
                let current = issuer
                    .authorize_model_in_transaction(
                        &mut *c,
                        secret,
                        Some(&old.price.model),
                        Some(&old.price.group),
                    )
                    .await
                    .map_err(authority::identity_error)?;
                if old.key_id.is_some()
                    || current.grant_id != original.grant_id
                    || current.client_id != original.client_id
                    || current.issuer != original.issuer
                    || current.resource != original.resource
                    || current.user_id != old.actor_user_id
                    || current.personal_account_id != old.payer_account_id
                    || current.personal_account_id != old.owner_account_id
                    || current.user_version != original.user_version
                    || current.consent_version != original.consent_version
                    || current.budget_credits != original.budget_credits
                {
                    return Err(Error::Forbidden);
                }
                let _ = authority::oauth_payer(&mut *c, &current).await?;
                if total > old.reserved {
                    authority::reject_new_model(&mut *c, current.user_id).await?;
                }
            }
            (None, None) => {
                let actor = authority::authenticate(&mut *c, secret).await?;
                if Some(actor.key) != old.key_id
                    || actor.user != old.actor_user_id
                    || actor.owner != old.owner_account_id
                {
                    return Err(Error::Forbidden);
                }
                authority::model_policy(&mut *c, secret, &old.price, peer).await?;
                if !authority::funding(&mut *c, &actor)
                    .await?
                    .iter()
                    .any(|p| p.id == old.payer_account_id)
                {
                    return Err(Error::Forbidden);
                }
            }
            _ => return Err(Error::Forbidden),
        }
        if total < old.reserved {
            return Err(Error::Invalid);
        }
        if total == old.reserved {
            return Ok(old);
        }
        sqlx::query(
            "UPDATE core_charging.requests SET reserved=$2,revision=revision+1 WHERE id=$1",
        )
        .bind(id)
        .bind(total)
        .execute(&mut *c)
        .await?;
        let charge = load(&mut *c, id).await?.charge;
        self.hold(&mut *c, &charge, at).await?;
        Ok(charge)
    }
    /// Persist cumulative usage BEFORE exposing corresponding output. Never use
    /// per-chunk rounded charges. Duplicate event IDs must have identical usage.
    pub async fn checkpoint(
        &self,
        id: &str,
        worker: &[u8; 32],
        event_id: &str,
        usage: Usage,
    ) -> Result<Charge> {
        if !valid_id(event_id) || event_id.len() > 120 {
            return Err(Error::Invalid);
        }
        let event_id = format!("usage:{event_id}");
        let detail = json!({"kind":"usage","usage":usage});
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        worker_matches(&stored, worker)?;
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
            commit(tx).await?;
            return Ok(stored.charge);
        }
        live(&stored.charge, now(&mut tx).await?)?;
        if stored.charge.state != "streaming" {
            return Err(Error::WrongState);
        }
        if let Some(proof) = contract::load(&mut tx, &stored.charge).await? {
            proof.check_usage(&stored.charge, usage)?;
        }
        audio::verify_usage(&mut tx, &stored.charge, usage).await?;
        Self::check_usage(&stored.charge, usage)?;
        if let Some(image) = usage.image {
            sqlx::query("UPDATE core_charging.requests SET input_tokens=$2,cached_tokens=$3,output_tokens=$4,image_usage=$5,revision=revision+1 WHERE id=$1")
                .bind(id).bind(usage.input).bind(usage.cached).bind(usage.output).bind(json(&image)?).execute(&mut *tx).await?;
        } else {
            sqlx::query("UPDATE core_charging.requests SET input_tokens=$2,cached_tokens=$3,output_tokens=$4,revision=revision+1 WHERE id=$1")
                .bind(id).bind(usage.input).bind(usage.cached).bind(usage.output).execute(&mut *tx).await?;
        }
        event(&mut tx, id, &event_id, detail).await?;
        let charge = load(&mut tx, id).await?.charge;
        commit(tx).await?;
        Ok(charge)
    }
    fn check_usage(charge: &Charge, usage: Usage) -> Result<i64> {
        if !usage.follows(charge.usage) {
            return Err(Error::Invalid);
        }
        let amount = charge.price.cost(usage)?;
        if amount > charge.reserved {
            return Err(Error::NeedReservation);
        }
        Ok(amount)
    }
    pub async fn heartbeat(&self, id: &str, worker: &[u8; 32], seconds: i64) -> Result<Charge> {
        if !(1..=300).contains(&seconds) {
            return Err(Error::Invalid);
        }
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        worker_matches(&stored, worker)?;
        let at = now(&mut tx).await?;
        live(&stored.charge, at)?;
        if !matches!(stored.charge.state.as_str(), "reserved" | "streaming") {
            return Err(Error::WrongState);
        }
        let lease = stored
            .charge
            .lease_until
            .max(at + seconds)
            .min(stored.charge.hard_deadline);
        sqlx::query(
            "UPDATE core_charging.requests SET lease_until=$2,revision=revision+1 WHERE id=$1",
        )
        .bind(id)
        .bind(lease)
        .execute(&mut *tx)
        .await?;
        let charge = load(&mut tx, id).await?.charge;
        commit(tx).await?;
        Ok(charge)
    }
    /// Cancellation or failure AFTER dispatch must settle authoritative partial
    /// usage; it is not a zero-cost release. Old membership need not remain active.
    pub async fn settle(
        &self,
        id: &str,
        worker: &[u8; 32],
        usage: Usage,
        outcome: Outcome,
    ) -> Result<Charge> {
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        worker_matches(&stored, worker)?;
        if stored.charge.state == "settled" {
            if stored.charge.usage != usage
                || stored.charge.outcome.as_deref() != Some(outcome.text())
            {
                return Err(Error::Conflict);
            }
            commit(tx).await?;
            return Ok(stored.charge);
        }
        live(&stored.charge, now(&mut tx).await?)?;
        if stored.charge.state != "streaming" {
            return Err(Error::WrongState);
        }
        let charge = self
            .finish(&mut tx, stored.charge, usage, outcome, None)
            .await?;
        commit(tx).await?;
        Ok(charge)
    }
    async fn finish(
        &self,
        c: &mut PgConnection,
        charge: Charge,
        usage: Usage,
        outcome: Outcome,
        evidence: Option<&str>,
    ) -> Result<Charge> {
        if charge.price.audio.is_some() != usage.audio.is_some()
            || charge.price.tool.is_some() != usage.tool.is_some()
            || charge.price.grounding.is_some() != usage.grounding.is_some()
        {
            return Err(Error::Invalid);
        }
        if let Some(proof) = contract::load(c, &charge).await? {
            proof.check_usage(&charge, usage)?;
            if charge.source == Source::Wallet
                && let Some(legacy) = proof.legacy_precharge()
            {
                model_unknown::legacy_terminal(c, &charge, usage).await?;
                if Self::terminal_amount_in_transaction(c, &charge, usage).await?
                    > legacy.max_billable()
                {
                    return Err(Error::Invalid);
                }
            }
        }
        audio::verify_usage(c, &charge, usage).await?;
        if !usage.follows(charge.usage) {
            return Err(Error::Invalid);
        }
        let image_no_receipt = charge.price.image.is_some()
            && usage == Usage::default()
            && matches!(outcome, Outcome::Failed | Outcome::Cancelled);
        if charge.price.image.is_some() && usage.image.is_none() && !image_no_receipt {
            return Err(Error::Invalid);
        }
        let amount = Self::terminal_amount_in_transaction(c, &charge, usage).await?;
        self.post_settlement(c, charge, usage, outcome, evidence, amount)
            .await
    }

    async fn post_settlement(
        &self,
        c: &mut PgConnection,
        charge: Charge,
        usage: Usage,
        outcome: Outcome,
        evidence: Option<&str>,
        amount: i64,
    ) -> Result<Charge> {
        let image_no_receipt = charge.price.image.is_some()
            && usage == Usage::default()
            && matches!(outcome, Outcome::Failed | Outcome::Cancelled);
        if amount > charge.reserved {
            return Err(Error::NeedReservation);
        }
        if charge.source == Source::Wallet && amount > 0 {
            let held: Option<i64> = sqlx::query_scalar(
                "SELECT CASE WHEN EXISTS(SELECT 1 FROM core_charging.usage_events
                   WHERE request_id=$1 AND event_id=$2) THEN
                   (SELECT COALESCE(sum(reserved),0)::bigint FROM core_charging.ledger_holds
                    WHERE request_id=$1 AND NOT closed) END",
            )
            .bind(&charge.id)
            .bind(WALLET_INITIAL_HOLD_EVENT)
            .fetch_one(&mut *c)
            .await?;
            if held.is_some_and(|held| held < amount) {
                // The original full spending limit and budgets were checked at
                // dispatch. Fund only the proven charge from spendable credits.
                self.ledger
                    .apply(
                        c,
                        command(
                            &charge,
                            &format!("reserve:{amount}"),
                            Change::Reserve { total: amount },
                        )?,
                    )
                    .await?;
            }
        }
        if image_no_receipt {
            if amount != 0 {
                return Err(Error::Invalid);
            }
            let changed = sqlx::query(
                "UPDATE core_image.operations SET state='failed',settled_credits=0 \
                 WHERE id=$1 AND state='dispatching' AND charge_id=$1 AND output IS NULL AND image_usage IS NULL",
            )
            .bind(&charge.id)
            .execute(&mut *c)
            .await?
            .rows_affected();
            if changed != 1 {
                return Err(Error::WrongState);
            }
        }
        self.ledger
            .apply(c, command(&charge, "settle", Change::Settle { amount })?)
            .await?;
        if let Some(image) = usage.image {
            sqlx::query("UPDATE core_charging.requests SET state='settled',input_tokens=$2,cached_tokens=$3,output_tokens=$4,settled=$5,outcome=$6,image_usage=$7,revision=revision+1 WHERE id=$1")
                .bind(&charge.id).bind(usage.input).bind(usage.cached).bind(usage.output).bind(amount)
                .bind(outcome.text()).bind(json(&image)?).execute(&mut *c).await?;
        } else {
            sqlx::query("UPDATE core_charging.requests SET state='settled',input_tokens=$2,cached_tokens=$3,output_tokens=$4,settled=$5,outcome=$6,revision=revision+1 WHERE id=$1")
                .bind(&charge.id).bind(usage.input).bind(usage.cached).bind(usage.output).bind(amount)
                .bind(outcome.text()).execute(&mut *c).await?;
        }
        event(
            c,
            &charge.id,
            "final",
            json!({"kind":"final","usage":usage,"outcome":outcome,"evidence":evidence,
                "counted_api_activity":counted_api_activity(usage)}),
        )
        .await?;
        let charge = load(c, &charge.id).await?.charge;
        record_channel_charge(c, &charge).await?;
        Ok(charge)
    }
    /// Safe only before start(). After upstream dispatch, use settle/reconcile.
    pub async fn release(&self, id: &str, worker: &[u8; 32]) -> Result<Charge> {
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        worker_matches(&stored, worker)?;
        if stored.charge.state == "released" {
            commit(tx).await?;
            return Ok(stored.charge);
        }
        if stored.charge.state != "reserved" {
            return Err(Error::WrongState);
        }
        self.release_unstarted(&mut tx, &stored.charge).await?;
        let charge = load(&mut tx, id).await?.charge;
        commit(tx).await?;
        Ok(charge)
    }
    async fn release_unstarted(&self, c: &mut PgConnection, charge: &Charge) -> Result<()> {
        self.ledger
            .apply(c, command(charge, "release", Change::Release)?)
            .await?;
        sqlx::query(
            "UPDATE core_charging.requests SET state='released',revision=revision+1 WHERE id=$1",
        )
        .bind(&charge.id)
        .execute(&mut *c)
        .await?;
        event(
            c,
            &charge.id,
            "release",
            json!({"kind":"release_before_dispatch"}),
        )
        .await?;
        let mut released = charge.clone();
        released.state = "released".into();
        record_channel_charge(c, &released).await
    }
    /// Trusted Rust recovery service only; do not expose as a Go/client action.
    /// Evidence must identify an authoritative provider result, not an estimate.
    pub async fn reconcile(
        &self,
        id: &str,
        expected_revision: i64,
        usage: Usage,
        outcome: Outcome,
        evidence: &str,
    ) -> Result<Charge> {
        Self::evidence(evidence)?;
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        if stored.charge.state == "settled" {
            let previous: Value = sqlx::query_scalar("SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id='final'")
                .bind(id).fetch_one(&mut *tx).await?;
            if stored.charge.usage != usage
                || stored.charge.outcome.as_deref() != Some(outcome.text())
                || previous.get("evidence").and_then(Value::as_str) != Some(evidence)
            {
                return Err(Error::Conflict);
            }
            commit(tx).await?;
            return Ok(stored.charge);
        }
        if stored.charge.state != "reconcile" || stored.charge.revision != expected_revision {
            return Err(Error::WrongState);
        }
        let legacy_wallet = stored.charge.source == Source::Wallet
            && contract::load(&mut tx, &stored.charge)
                .await?
                .is_some_and(|proof| proof.legacy_precharge().is_some());
        let charge = if legacy_wallet {
            self.finish_legacy_wallet(&mut tx, stored.charge, usage, outcome, Some(evidence))
                .await?
        } else {
            self.finish(&mut tx, stored.charge, usage, outcome, Some(evidence))
                .await?
        };
        commit(tx).await?;
        Ok(charge)
    }
    /// Bounded recovery. Expired streams retain the entire hold, even with zero
    /// locally observed output. A process crash is not proof of no provider use.
    // @mark model.recovery role=authority
    pub async fn recover_expired(&self, limit: i64) -> Result<Vec<Charge>> {
        if !(1..=1000).contains(&limit) {
            return Err(Error::Invalid);
        }
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM core_charging.requests WHERE state IN ('reserved','streaming') \
             AND lease_until<=floor(extract(epoch FROM clock_timestamp()))::bigint ORDER BY lease_until,id LIMIT $1",
        ).bind(limit).fetch_all(&self.pool).await?;
        let mut recovered = Vec::new();
        for id in ids {
            let mut tx = self.begin().await?;
            lock(&mut tx, &id).await?;
            let stored = load(&mut tx, &id).await?;
            if stored.charge.lease_until > now(&mut tx).await? {
                continue;
            }
            match stored.charge.state.as_str() {
                "reserved" => self.release_unstarted(&mut tx, &stored.charge).await?,
                "streaming" => {
                    sqlx::query("UPDATE core_charging.requests SET state='reconcile',revision=revision+1 WHERE id=$1")
                        .bind(&id).execute(&mut *tx).await?;
                    event(
                        &mut tx,
                        &id,
                        "recovery",
                        json!({"kind":"unknown_provider_usage","hold_retained":true}),
                    )
                    .await?;
                }
                _ => continue,
            }
            let charge = load(&mut tx, &id).await?.charge;
            commit(tx).await?;
            recovered.push(charge);
        }
        Ok(recovered)
    }
    /// Internal recovery read: READ COMMITTED intentionally takes a fresh
    /// snapshot AFTER the advisory lock. It waits for any unknown commit to
    /// resolve before reporting absence. Not an unauthenticated status endpoint.
    pub async fn resolve(&self, id: &str) -> Result<Option<Charge>> {
        let mut tx = self.pool.begin().await?;
        for statement in [
            "SET TRANSACTION ISOLATION LEVEL READ COMMITTED",
            "SET LOCAL lock_timeout='2s'",
            "SET LOCAL statement_timeout='5s'",
        ] {
            sqlx::query(statement).execute(&mut *tx).await?;
        }
        lock(&mut tx, id).await?;
        let result = select_stored(&mut tx, id, false).await?.map(|s| s.charge);
        commit(tx).await?;
        Ok(result)
    }
    pub(crate) async fn reservation_contract(
        &self,
        id: &str,
    ) -> Result<(Charge, ReservationContract)> {
        // @context-fold begin read-frozen-reservation-contract
        let mut tx = self.pool.begin().await?;
        for statement in [
            "SET TRANSACTION ISOLATION LEVEL READ COMMITTED",
            "SET LOCAL lock_timeout='2s'",
            "SET LOCAL statement_timeout='5s'",
        ] {
            sqlx::query(statement).execute(&mut *tx).await?;
        }
        lock(&mut tx, id).await?;
        let stored = select_stored(&mut tx, id, false)
            .await?
            .ok_or(Error::NotFound)?;
        let proof = contract::load(&mut tx, &stored.charge)
            .await?
            .ok_or(Error::Invalid)?;
        commit(tx).await?;
        Ok((stored.charge, proof))
        // @context-fold end read-frozen-reservation-contract
    }

    /// Resolve an unknown reservation ACK without another reserve or a new ID.
    pub(crate) async fn resolve_prepared_model(
        &self,
        request: &Request,
        worker: &[u8; 32],
        basis: ReservationBasis,
        prepared: &PreparedReservation,
    ) -> Result<Charge> {
        // @context-fold begin resolve-prepared-reservation
        // Resolve after any writer holding this ID has committed. A SERIALIZABLE
        // snapshot taken before waiting can still report a committed row absent.
        let mut tx = self.pool.begin().await?;
        for statement in [
            "SET TRANSACTION ISOLATION LEVEL READ COMMITTED",
            "SET LOCAL lock_timeout='2s'",
            "SET LOCAL statement_timeout='5s'",
        ] {
            sqlx::query(statement).execute(&mut *tx).await?;
        }
        lock(&mut tx, &request.id).await?;
        let stored = select_stored(&mut tx, &request.id, false)
            .await?
            .ok_or(Error::CommitUnknown)?;
        worker_matches(&stored, worker)?;
        let spec = prepared_admission_spec(
            request,
            Some(basis),
            stored.charge.price.user_trust.is_some(),
            Some(prepared),
        )?;
        let proof = contract::load(&mut tx, &stored.charge)
            .await?
            .ok_or(Error::Conflict)?;
        if stored.spec != spec
            || proof != prepared.freeze(&stored.charge, &contract::hex_digest(&spec))?
        {
            return Err(Error::Conflict);
        }
        commit(tx).await?;
        Ok(stored.charge)
        // @context-fold end resolve-prepared-reservation
    }

    /// Trusted refund service only. The original payer, subscription window and
    /// budget attribution stay fixed, even after key revocation/team removal.
    pub async fn refund(
        &self,
        id: &str,
        refund_id: &str,
        amount: i64,
        evidence: &str,
    ) -> Result<Charge> {
        Self::evidence(evidence)?;
        if !valid_id(refund_id) || amount <= 0 {
            return Err(Error::Invalid);
        }
        let mut tx = self.begin().await?;
        lock(&mut tx, id).await?;
        let stored = load(&mut tx, id).await?;
        if let Some(row) = sqlx::query("SELECT amount,evidence FROM core_charging.refunds WHERE request_id=$1 AND refund_id=$2")
            .bind(id).bind(refund_id).fetch_optional(&mut *tx).await?
        {
            if row.try_get::<i64, _>("amount")? != amount || row.try_get::<String, _>("evidence")? != evidence {
                return Err(Error::Conflict);
            }
            commit(tx).await?;
            return Ok(stored.charge);
        }
        let charge = stored.charge;
        if charge.state != "settled" || amount > charge.settled - charge.refunded {
            return Err(Error::Invalid);
        }
        self.ledger
            .apply(
                &mut tx,
                command(
                    &charge,
                    &format!("refund:{refund_id}"),
                    Change::Refund { amount },
                )?,
            )
            .await?;
        sqlx::query("INSERT INTO core_charging.refunds(request_id,refund_id,amount,evidence) VALUES ($1,$2,$3,$4)")
            .bind(id).bind(refund_id).bind(amount).bind(evidence).execute(&mut *tx).await?;
        sqlx::query("UPDATE core_charging.requests SET refunded=refunded+$2,revision=revision+1 WHERE id=$1")
            .bind(id).bind(amount).execute(&mut *tx).await?;
        let charge = load(&mut tx, id).await?.charge;
        record_channel_charge(&mut tx, &charge).await?;
        commit(tx).await?;
        Ok(charge)
    }
    fn evidence(evidence: &str) -> Result<()> {
        if evidence.trim().is_empty()
            || evidence.len() > 500
            || matches!(
                evidence,
                operator_writeoff::KIND
                    | operator_writeoff::SPECIAL_KIND
                    | route_attempts::WALLET_ERROR_WAIVER
            )
        {
            Err(Error::Invalid)
        } else {
            Ok(())
        }
    }
    /// Budget changes keep stable scope/issuer/period identity. Changing a cap
    /// never clears history. A second issuer adds a constraint, not an override.
    pub async fn set_budget(&self, session: &str, budget: &Budget) -> Result<i64> {
        budget.validate()?;
        let mut tx = self.begin().await?;
        let actor = authority::authenticate(&mut tx, session).await?;
        authority::manage_budget(&mut tx, &actor, budget).await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO core_charging.budgets(scope,account_id,user_id,key_id,issuer_user_id,period,anchor,seconds,limit_credits) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) \
             ON CONFLICT (scope,account_id,user_id,key_id,issuer_user_id,period,anchor,seconds) \
             DO UPDATE SET limit_credits=EXCLUDED.limit_credits,unlimited=FALSE,display_limit_credits=NULL,revision=core_charging.budgets.revision+1 RETURNING id",
        )
        .bind(&budget.scope).bind(budget.account_id).bind(budget.user_id).bind(budget.key_id)
        .bind(actor.user).bind(&budget.period).bind(budget.anchor).bind(budget.seconds).bind(budget.limit)
        .fetch_one(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO core_charging.policy_events(actor_user_id,budget_id,detail) VALUES ($1,$2,$3)",
        )
        .bind(actor.user)
        .bind(id)
        .bind(json(budget)?)
        .execute(&mut *tx)
        .await?;
        commit(tx).await?;
        Ok(id)
    }
}
