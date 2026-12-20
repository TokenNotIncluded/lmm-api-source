//! Read-only Web projections of immutable model requests.
//! Self means actor + personal key owner, NOT wallet payer: team-funded personal
//! keys are included, team-owned keys are not. Route/channel evidence requires
//! an administrator. Core credits are exact (500,000/USD); holds are never consumption.
//! Administrator data includes all actors/accounts and marks historical imports
//! as uncovered; neither opening counters nor archived quota become native usage.
mod channel;
pub(crate) mod channel_projection;
mod export;
mod log_details;
pub(crate) mod personal_summary;
pub(crate) mod receipts;
pub(crate) use channel::{ChannelUsage, ChannelUsageError, channel_totals, channel_usage};
mod settlement_timeline;
pub mod task_log;

#[cfg(test)]
use crate::billing::charging::{Price, Source};
use crate::{
    billing::{CREDITS_PER_USD, charging::Usage},
    identity::{self, CredentialKind, IdentityError},
};
use axum::{
    Json, Router,
    extract::Request,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
#[cfg(test)]
use receipts::JS_SAFE;
use receipts::{
    Amounts, InvalidReceipt, ReceiptValidation, Refund, StoredCommand, ValidatedRequest, add, safe,
    usd,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row, postgres::PgRow};
use std::collections::{BTreeMap, HashMap, HashSet};
use tokio_stream::StreamExt;

const DEFAULT_WINDOW: i64 = 31 * 86400;
const MAX_WINDOW: i64 = 365 * 86400;
const MAX_OFFSET: i64 = 100_000;
const MAX_BUCKETS: usize = 10_000;

#[derive(Clone)]
pub struct UsageStore {
    pool: PgPool,
}
impl UsageStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug)]
enum Error {
    Identity(IdentityError),
    Invalid,
    Storage,
    Collision,
    TooManyBuckets,
    NotFound,
}
impl From<sqlx::Error> for Error {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}
impl From<InvalidReceipt> for Error {
    fn from(_: InvalidReceipt) -> Self {
        Self::Storage
    }
}
impl From<IdentityError> for Error {
    fn from(e: IdentityError) -> Self {
        Self::Identity(e)
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct UsageQuery {
    p: Option<i64>,
    page_size: Option<i64>,
    r#type: Option<i16>,
    start_timestamp: Option<i64>,
    end_timestamp: Option<i64>,
    model_name: Option<String>,
    token_name: Option<String>,
    group: Option<String>,
    request_id: Option<String>,
    default_time: Option<String>,
    username: Option<String>,
    channel: Option<i64>,
    upstream_request_id: Option<String>,
    status: Option<String>,
    http_status: Option<u16>,
    request_result: Option<String>,
    settlement_status: Option<String>,
    min_duration_ms: Option<f64>,
    max_duration_ms: Option<f64>,
    sort_order: Option<String>,
}
struct Filter {
    start: i64,
    end: i64,
    page: i64,
    size: i64,
    offset: i64,
}
impl UsageQuery {
    fn validate_export(&self) -> Result<(), Error> {
        if self.p.is_some() || self.page_size.is_some() {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    fn validate(&self, now: i64, administrator: bool) -> Result<Filter, Error> {
        let end = self.end_timestamp.unwrap_or(now);
        let start = self
            .start_timestamp
            .unwrap_or(end.saturating_sub(DEFAULT_WINDOW).max(0));
        let page = self.p.unwrap_or(1);
        let size = self.page_size.unwrap_or(20);
        let offset = page
            .checked_sub(1)
            .and_then(|p| p.checked_mul(size))
            .ok_or(Error::Invalid)?;
        if start < 0
            || end < start
            || end > 253402300799
            || end - start > MAX_WINDOW
            || page < 1
            || !(1..=100).contains(&size)
            || !(0..=MAX_OFFSET).contains(&offset)
            || self.r#type.is_some_and(|t| !(0..=7).contains(&t))
            || self
                .default_time
                .as_deref()
                .is_some_and(|t| !matches!(t, "hour" | "day" | "week" | "month"))
            || self.channel.is_some_and(|c| {
                !(0..=receipts::JS_SAFE).contains(&c) || (!administrator && c != 0)
            })
            || (!administrator && self.username.as_deref().is_some_and(|v| !v.is_empty()))
            || self
                .status
                .as_deref()
                .is_some_and(|s| !matches!(s, "" | "success" | "error" | "pending" | "refunded"))
            || self
                .request_result
                .as_deref()
                .is_some_and(|value| !matches!(value, "success" | "error" | "disconnected"))
            || self
                .http_status
                .is_some_and(|code| !(100..=599).contains(&code))
            || self.settlement_status.as_deref().is_some_and(|value| {
                !matches!(value, "pending" | "settled" | "released" | "refunded")
            })
            || self
                .sort_order
                .as_deref()
                .is_some_and(|s| !matches!(s, "asc" | "desc"))
            || self
                .min_duration_ms
                .is_some_and(|v| !v.is_finite() || !(0.0..=86_400_000.0).contains(&v))
            || self
                .max_duration_ms
                .is_some_and(|v| !v.is_finite() || !(0.0..=86_400_000.0).contains(&v))
            || matches!((self.min_duration_ms, self.max_duration_ms), (Some(min), Some(max)) if min > max)
            || self
                .upstream_request_id
                .as_deref()
                .is_some_and(|v| v.len() > 256 || v.chars().any(char::is_control))
            || [
                &self.username,
                &self.model_name,
                &self.token_name,
                &self.group,
                &self.request_id,
            ]
            .iter()
            .any(|s| {
                s.as_deref()
                    .is_some_and(|v| v.len() > 128 || v.chars().any(char::is_control))
            })
        {
            return Err(Error::Invalid);
        }
        Ok(Filter {
            start,
            end,
            page,
            size,
            offset,
        })
    }

    fn matches(&self, request: &ValidatedRequest, details: &log_details::LogDetails) -> bool {
        let status = match self.status.as_deref().unwrap_or_default() {
            "success" => request.succeeded(details.request_result(request)),
            "error" => request.failed(details.request_result(request)),
            "pending" => request.held(),
            "refunded" => request.settled() && request.amounts.refunded > 0,
            _ => true,
        };
        status
            && self
                .http_status
                .is_none_or(|code| details.status_code(request) == Some(code))
            && self
                .request_result
                .as_deref()
                .is_none_or(|value| details.request_result(request) == Some(value))
            && self
                .settlement_status
                .as_deref()
                .is_none_or(|value| request.settlement_status() == value)
            && self
                .channel
                .filter(|c| *c != 0)
                .is_none_or(|c| details.channel == Some(c))
            && self
                .upstream_request_id
                .as_deref()
                .filter(|v| !v.is_empty())
                .is_none_or(|v| details.upstream_request_id() == Some(v))
            && self.min_duration_ms.is_none_or(|min| {
                details
                    .duration_ms()
                    .is_some_and(|duration| duration >= min)
            })
            && self.max_duration_ms.is_none_or(|max| {
                details
                    .duration_ms()
                    .is_some_and(|duration| duration <= max)
            })
    }
}

// Usage readers validate bounded request batches and stream all their receipts;
// bounded output representations still fail closed.
const SELECT_REQUESTS: &str = r#"
 SELECT r.*,(SELECT pc.detail FROM core_charging.usage_events pc WHERE pc.request_id=r.id AND pc.event_id='reservation-contract:v1') AS pricing_contract,
   (SELECT pa.detail FROM core_charging.usage_events pa WHERE pa.request_id=r.id AND pa.event_id='reservation-admission:v1') AS pricing_admission,
   (SELECT po.detail FROM core_charging.usage_events po WHERE po.request_id=r.id AND po.event_id='provider-observation:terminal') AS pricing_observation, a.kind AS payer_kind, coalesce(k.name,r.oauth_source->>'client_id','') AS token_name,
   (SELECT w.detail FROM core_charging.usage_events w WHERE w.request_id=r.id AND w.event_id IN ('operator-model-writeoff:v1','operator-expired-special-writeoff:v1')) AS writeoff_event,
   e.detail AS final_event
 FROM core_charging.requests r
 JOIN core_identity.accounts a ON a.id=r.payer_account_id
 LEFT JOIN core_identity.api_key_settings k ON k.credential_id=r.key_id
 LEFT JOIN core_charging.usage_events e ON e.request_id=r.id AND e.event_id='final'
 WHERE r.actor_user_id=$1 AND r.owner_account_id=$2 AND r.authorized_at BETWEEN $3 AND $4
   AND ($5=0 OR CASE WHEN r.state='settled' AND r.outcome='completed' THEN 2 ELSE 5 END=$5)
   AND ($6='' OR r.price->>'model'=$6) AND ($7='' OR coalesce(k.name,r.oauth_source->>'client_id','')=$7)
   AND ($8='' OR r.price->>'group'=$8) AND ($9='' OR r.id=$9)
 ORDER BY r.authorized_at DESC,r.id DESC
"#;

// Presentation compatibility only. request_id is the sole canonical identity.
// Hashes can collide across pages; never use this number as storage authority.
fn presentation_id(request_id: &str) -> i64 {
    let hash = Sha256::digest(request_id.as_bytes());
    let n = u64::from_be_bytes(hash[..8].try_into().unwrap()) & ((1 << 52) - 1);
    n.max(1) as i64
}
// Validate a bounded request batch in the caller's existing snapshot. Receipt
// streams have no per-request row cap and share the exact owner-backfill validator.
async fn validate_usage_batch(
    c: &mut sqlx::PgConnection,
    rows: Vec<PgRow>,
) -> Result<Vec<ValidatedRequest>, Error> {
    validate_usage_batch_with(c, rows, ReceiptValidation::new).await
}

// Used only by the exact-string personal summary. Public JSON-number readers
// retain validate_usage_batch and its original identity bounds.
async fn validate_personal_usage_batch(
    c: &mut sqlx::PgConnection,
    rows: Vec<PgRow>,
) -> Result<Vec<ValidatedRequest>, Error> {
    validate_usage_batch_with(c, rows, ReceiptValidation::new_exact_identifiers).await
}

async fn validate_usage_batch_with(
    c: &mut sqlx::PgConnection,
    rows: Vec<PgRow>,
    validator: fn(&PgRow) -> Result<ReceiptValidation, InvalidReceipt>,
) -> Result<Vec<ValidatedRequest>, Error> {
    let mut order = Vec::with_capacity(rows.len());
    let mut validators = HashMap::with_capacity(rows.len());
    for row in rows {
        let id: String = row.try_get("id")?;
        if validators.insert(id.clone(), validator(&row)?).is_some() {
            return Err(Error::Storage);
        }
        order.push(id);
    }
    if order.is_empty() {
        return Ok(Vec::new());
    }
    {
        let mut commands = sqlx::query("SELECT request_id,operation_id,command FROM core_charging.ledger_commands WHERE request_id=ANY($1) ORDER BY request_id COLLATE \"C\",operation_id COLLATE \"C\"")
            .bind(&order).fetch(&mut *c);
        while let Some(row) = commands.next().await {
            let row = row?;
            let id: String = row.try_get("request_id")?;
            validators
                .get_mut(&id)
                .ok_or(Error::Storage)?
                .command(StoredCommand {
                    operation_id: row.try_get("operation_id")?,
                    command: row.try_get("command")?,
                })?;
        }
    }
    {
        let mut refunds = sqlx::query("SELECT request_id,refund_id,amount FROM core_charging.refunds WHERE request_id=ANY($1) ORDER BY request_id COLLATE \"C\",refund_id COLLATE \"C\"")
            .bind(&order).fetch(&mut *c);
        while let Some(row) = refunds.next().await {
            let row = row?;
            let id: String = row.try_get("request_id")?;
            validators
                .get_mut(&id)
                .ok_or(Error::Storage)?
                .refund(Refund {
                    refund_id: row.try_get("refund_id")?,
                    amount: row.try_get("amount")?,
                })?;
        }
    }
    order
        .into_iter()
        .map(|id| Ok(validators.remove(&id).ok_or(Error::Storage)?.finish()?))
        .collect()
}

impl ValidatedRequest {
    fn measured_text(&self) -> bool {
        self.price.image.is_none()
            && self.price.tool.is_none()
            && self
                .usage
                .text_request
                .is_none_or(|receipt| receipt.completed_requests() == 1)
    }
    fn billing_method(&self) -> &'static str {
        if self.price.tool.is_some() {
            "per_successful_request"
        } else if self.price.text_request.is_some() {
            "per_completed_request"
        } else {
            "measured_usage"
        }
    }
    fn settlement_status(&self) -> &'static str {
        match self.state.as_str() {
            "settled" if self.amounts.refunded > 0 => "refunded",
            "settled" => "settled",
            "released" => "released",
            _ => "pending", // reserved, streaming or reconcile in a validated request
        }
    }
    fn succeeded(&self, request_result: Option<&str>) -> bool {
        self.settled()
            && self.outcome.as_deref() == Some("completed")
            && request_result != Some("disconnected")
    }
    fn failed(&self, request_result: Option<&str>) -> bool {
        if self.held() {
            // A failed request can still have an open financial hold.
            matches!(request_result, Some("error" | "disconnected"))
        } else {
            !self.succeeded(request_result)
        }
    }
    fn provider_status(&self) -> Option<u16> {
        if !self.settled() {
            return None;
        }
        self.usage
            .tool
            .map(|receipt| receipt.http_status)
            .or(match self.usage.text_request {
                Some(crate::billing::text_request_price::TextRequestUsage::Rejected {
                    http_status,
                    ..
                }) => Some(http_status),
                _ => None,
            })
    }
    fn log(&self) -> Value {
        let image = self.price.image.is_some();
        let tool = self.price.tool.is_some();
        let text = self.measured_text();
        let mut other = json!({"credential_source":self.credential_source,"request_state":self.state,"usage_status":if self.settled() {"settled"}else{"incomplete"},
            "reserved_credits":if self.held() {self.held_credits}else{0},
            "pricing_dimension":if image {"image"}else if tool {"tool"}else{"text"},
            "billing_method":self.billing_method(),
            "completed_requests":self.usage.text_request.filter(|_|self.settled()).map(|u|u.completed_requests()),
            "tool_kind":self.price.tool.as_ref().map(|p|p.kind.protocol_name()),
            "tool_requests":self.usage.tool.filter(|_|self.settled()).map(|u|u.successful_requests),
            "provider_http_status":self.provider_status(),
            "grounded_requests":self.usage.grounding.filter(|_|self.settled()).map(|u|u.grounded_requests),
            "tool_input_tokens":self.usage.grounding.filter(|_|self.settled()).and_then(|u|u.tool_input_tokens),
            "token_usage_available":self.settled() && text,
            "output_image_count":self.usage.image.filter(|_|self.settled()).map(|u|u.output_images),
            "cache_tokens":if self.settled() && text {Some(self.usage.cached)}else{None},
            "billing_source":if self.subscription() {"subscription"}else{"wallet"},
            "payer_kind":self.payer_kind,"pricing_credits_per_usd":CREDITS_PER_USD,
            "platform_sponsored":self.sponsored,
            "billing_basis":"incomplete","wallet_debit_supported":false});
        let mut item = json!({"id":presentation_id(&self.id),"request_id":self.id,"user_id":self.user,"token_id":self.key,
            "created_at":self.at,"type":if self.settled() && self.outcome.as_deref()==Some("completed") {2}else{5},
            "content":self.outcome.clone().unwrap_or_else(||format!("Model request {}; no final usage receipt",self.state)),
            "model_name":self.price.model,"group":self.price.group,"token_name":self.token_name,"state":self.state,
            "payer_kind":self.payer_kind,"team_funded":self.payer_kind=="team","subscription_funded":self.subscription(),
            "platform_sponsored":self.sponsored,
            "quota":null,"gross_settled_credits":null,"refunded_credits":null,"net_consumption_credits":null,
            "quota_money_available":false,"billing_basis":"incomplete","wallet_debit_supported":false,
            "pricing_dimension":if image {"image"}else if tool {"tool"}else{"text"},"token_usage_available":self.settled() && text,
            "billing_method":self.billing_method(),
            "completed_requests":self.usage.text_request.filter(|_|self.settled()).map(|u|u.completed_requests()),
            "tool_kind":self.price.tool.as_ref().map(|p|p.kind.protocol_name()),
            "tool_requests":self.usage.tool.filter(|_|self.settled()).map(|u|u.successful_requests),
            "provider_http_status":self.provider_status(),
            "outcome":self.outcome,
            "grounded_requests":self.usage.grounding.filter(|_|self.settled()).map(|u|u.grounded_requests),
            "output_image_count":self.usage.image.filter(|_|self.settled()).map(|u|u.output_images)});
        if self.settled() {
            self.amounts.project(&mut item);
            self.amounts.project(&mut other);
            if text {
                item["prompt_tokens"] = json!(self.usage.input);
                item["completion_tokens"] = json!(self.usage.output);
                if let Some(created) = self.usage.cache_creation {
                    other["cache_creation_tokens"] = json!(created.total);
                    other["cache_creation_tokens_5m"] = json!(created.five_minute);
                    other["cache_creation_tokens_1h"] = json!(created.one_hour);
                    if let Some(twelve_hour) = created.twelve_hour {
                        other["cache_creation_tokens_12h"] = json!(twelve_hour);
                    }
                }
            }
        }
        item["other"] = json!(other.to_string());
        item
    }
}
#[derive(Default)]
struct Summary {
    amounts: Amounts,
    reserved: i64,
    incomplete: i64,
    rpm: i64,
    tpm: i64,
    tokens: i64,
    team_net: i64,
    personal_wallet_source_net: i64,
    sponsored_net: i64,
    session_sources: bool,
    images: i64,
    tool_requests: i64,
    completed_requests: i64,
    grounded_requests: i64,
    cache: CacheSummary,
    total_count: i64,
    success_count: i64,
    error_count: i64,
    pending_count: i64,
    refunded_count: i64,
    input_tokens: i64,
    output_tokens: i64,
}
#[derive(Default)]
struct CacheSummary {
    read: i64,
    writes: [i64; 4],
    missing: [bool; 4],
}
impl CacheSummary {
    fn include(&mut self, usage: Usage) -> Result<(), Error> {
        add(&mut self.read, usage.cached)?;
        let creation = usage.cache_creation;
        for (index, count) in [
            creation.map(|c| c.total),
            creation.and_then(|c| c.five_minute),
            creation.and_then(|c| c.one_hour),
            creation.and_then(|c| c.twelve_hour),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(count) = count {
                add(&mut self.writes[index], count)?;
            } else {
                self.missing[index] = true;
            }
        }
        Ok(())
    }
    fn project(&self, value: &mut Value) {
        value["cache_read_tokens"] = json!(self.read);
        for (index, name) in [
            "cache_write_tokens",
            "cache_write_5m_tokens",
            "cache_write_1h_tokens",
            "cache_write_12h_tokens",
        ]
        .into_iter()
        .enumerate()
        {
            value[name] = json!((!self.missing[index]).then_some(self.writes[index]));
        }
    }
}
fn recent(at: i64, now: i64) -> bool {
    at > now - 60 && at <= now
}
impl Summary {
    fn include(
        &mut self,
        r: &ValidatedRequest,
        now: i64,
        request_result: Option<&str>,
    ) -> Result<(), Error> {
        add(&mut self.total_count, 1)?;
        if r.held() {
            add(&mut self.pending_count, 1)?;
        }
        if r.succeeded(request_result) {
            add(&mut self.success_count, 1)?;
        } else if r.failed(request_result) {
            add(&mut self.error_count, 1)?;
        }
        if r.settled() && r.amounts.refunded > 0 {
            add(&mut self.refunded_count, 1)?;
        }
        self.session_sources |=
            matches!(r.credential_source, "drawing_session" | "assistant_session");
        if r.held() {
            add(&mut self.reserved, r.held_credits)?;
            add(&mut self.incomplete, 1)?;
        }
        if r.settled() {
            if r.measured_text() {
                self.cache.include(r.usage)?;
                add(&mut self.input_tokens, r.usage.input)?;
                add(&mut self.output_tokens, r.usage.output)?;
            }
            if let Some(tool) = r.usage.tool {
                add(&mut self.tool_requests, i64::from(tool.successful_requests))?;
            }
            if let Some(text) = r.usage.text_request {
                add(
                    &mut self.completed_requests,
                    i64::from(text.completed_requests()),
                )?;
            }
            if let Some(grounding) = r.usage.grounding {
                add(
                    &mut self.grounded_requests,
                    i64::from(grounding.grounded_requests),
                )?;
            }
            if let Some(image) = r.usage.image {
                add(&mut self.images, i64::from(image.output_images))?;
            }
            self.amounts.accumulate(r.amounts)?;
            add(&mut self.tokens, r.usage.input + r.usage.output)?;
            if r.payer_kind == "team" {
                add(&mut self.team_net, r.amounts.net())?;
            }
            if r.payer_kind == "personal" && r.payer_is_owner && !r.subscription() {
                add(&mut self.personal_wallet_source_net, r.amounts.net())?;
            }
            if r.sponsored {
                add(&mut self.sponsored_net, r.amounts.net())?;
            }
            if recent(r.at, now) {
                add(&mut self.rpm, 1)?;
                add(&mut self.tpm, r.usage.input + r.usage.output)?;
            }
        }
        Ok(())
    }
    fn project(&self) -> Value {
        let mut data = json!({"rpm":self.rpm,"tpm":self.tpm,"reserved_credits":self.reserved,"incomplete_count":self.incomplete,
            "rate_window_seconds":60,"total_count":self.total_count,"success_count":self.success_count,
            "error_count":self.error_count,"pending_count":self.pending_count,"refunded_count":self.refunded_count,
            "input_tokens":self.input_tokens,"output_tokens":self.output_tokens,"total_tokens":self.tokens,
            "usage_scope":if self.session_sources {"actor_personal_usage"}else{"actor_personal_key"},"settlement_scope":"settled_requests","spending_scope":"all_payers","team_funded_quota":self.team_net,
            "output_image_count":self.images,"token_count_scope":"settled_text_requests",
            "tool_requests":self.tool_requests,"grounded_requests":self.grounded_requests,
            "completed_requests":self.completed_requests,
            "platform_sponsored_quota":self.sponsored_net,
            "personal_wallet_quota":self.personal_wallet_source_net,"personal_wallet_quota_basis":"wallet_source_net_consumption_not_debit"});
        self.amounts.project(&mut data);
        self.cache.project(&mut data);
        data
    }
}
#[derive(Default)]
struct Bucket {
    amounts: Amounts,
    tokens: i64,
    count: i64,
    image_count: i64,
    tool_requests: i64,
    completed_requests: i64,
    grounded_requests: i64,
    has_images: bool,
    has_tools: bool,
    has_request_price: bool,
    has_grounding: bool,
    has_text: bool,
    has_session_sources: bool,
}
#[derive(Clone, Copy)]
enum Projection {
    Logs,
    Stats,
    Data,
    AdministratorData,
    AdministratorLogs,
    AdministratorStats,
    Export,
    AdministratorExport,
    Request,
    AdministratorRequest,
}
impl Projection {
    fn administrator(self) -> bool {
        matches!(
            self,
            Self::AdministratorData
                | Self::AdministratorLogs
                | Self::AdministratorStats
                | Self::AdministratorExport
                | Self::AdministratorRequest
        )
    }
    fn export(self) -> bool {
        matches!(self, Self::Export | Self::AdministratorExport)
    }
    fn detail(self) -> bool {
        matches!(self, Self::Request | Self::AdministratorRequest)
    }
}
enum ReadOutput {
    Json(Value),
    Csv(Vec<u8>),
}
impl UsageStore {
    async fn read(
        &self,
        secret: &str,
        q: UsageQuery,
        projection: Projection,
    ) -> Result<ReadOutput, Error> {
        let administrator = projection.administrator();
        let mut tx = self.pool.begin().await?;
        sqlx::query(if administrator {
            "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY"
        } else {
            "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ"
        })
        .execute(&mut *tx)
        .await?;
        let actor = if administrator {
            identity::authorize_admin_read_snapshot(&mut tx, secret)
                .await
                .map_err(|error| match error {
                    identity::admin_users::AdminUsersError::Unauthorized => {
                        Error::Identity(IdentityError::Unauthorized)
                    }
                    identity::admin_users::AdminUsersError::Forbidden => {
                        Error::Identity(IdentityError::Forbidden)
                    }
                    _ => Error::Storage,
                })?
        } else {
            identity::authorize_in_transaction(&mut tx, secret).await?
        };
        if actor.credential_kind != CredentialKind::Session {
            return Err(IdentityError::Forbidden.into());
        }
        safe(actor.user_id)?;
        let owner: i64 =
            sqlx::query_scalar("SELECT personal_account_id FROM core_identity.users WHERE id=$1")
                .bind(actor.user_id)
                .fetch_one(&mut *tx)
                .await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM transaction_timestamp()))::bigint")
                .fetch_one(&mut *tx)
                .await?;
        let mut f = q.validate(now, administrator)?;
        if projection.export() {
            q.validate_export()?;
        }
        if projection.detail() {
            q.validate_export()?;
            if q.request_id.as_deref().is_none_or(|id| id.is_empty())
                || q.start_timestamp.is_some()
                || q.end_timestamp.is_some()
                || q.r#type.is_some()
                || q.model_name.is_some()
                || q.token_name.is_some()
                || q.group.is_some()
                || q.username.is_some()
                || q.channel.is_some()
                || q.upstream_request_id.is_some()
                || q.status.is_some()
                || q.http_status.is_some()
                || q.request_result.is_some()
                || q.settlement_status.is_some()
                || q.min_duration_ms.is_some()
                || q.max_duration_ms.is_some()
                || q.sort_order.is_some()
                || q.default_time.is_some()
            {
                return Err(Error::Invalid);
            }
            f.start = 0;
            f.end = 253402300799;
        }
        let selected_user = if administrator {
            if let Some(username) = q.username.as_deref().filter(|name| !name.is_empty()) {
                let user = sqlx::query_scalar::<_, i64>(
                    "SELECT user_id FROM core_identity.user_profiles WHERE username=$1",
                )
                .bind(username)
                .fetch_optional(&mut *tx)
                .await?;
                // Zero is not a valid actor: an unknown username selects an empty
                // result while retaining the requested projection's response shape.
                Some(user.unwrap_or(0))
            } else {
                None
            }
        } else {
            Some(actor.user_id)
        };
        let mut summary = Summary::default();
        let mut performance = log_details::PerformanceSummary::default();
        let mut csv = projection
            .export()
            .then(|| export::NativeCsv::new_for_scope(administrator))
            .transpose()?;
        let mut total = 0;
        let mut items = Vec::new();
        let mut ids = HashSet::new();
        let mut buckets: BTreeMap<(i64, i64, String, String, bool, bool), Bucket> = BTreeMap::new();
        {
            // Keep the indexed personal query unchanged; only the authenticated
            // administrator projection can omit the user/account restrictions.
            let selection = if administrator {
                SELECT_REQUESTS.replace(
                    "WHERE r.actor_user_id=$1 AND r.owner_account_id=$2",
                    "WHERE ($1::bigint IS NULL OR r.actor_user_id=$1) \
                     AND ($2::bigint IS NULL OR r.owner_account_id=$2)",
                )
            } else {
                SELECT_REQUESTS.to_owned()
            };
            let selection = if q.sort_order.as_deref() == Some("asc") {
                selection.replace(
                    "ORDER BY r.authorized_at DESC,r.id DESC",
                    "ORDER BY r.authorized_at ASC,r.id ASC",
                )
            } else {
                selection
            };
            let selection = format!("DECLARE lmm_usage_reader NO SCROLL CURSOR FOR {selection}");
            sqlx::query(sqlx::AssertSqlSafe::<&str>(&selection))
                .bind(selected_user)
                .bind((!administrator).then_some(owner))
                .bind(f.start)
                .bind(f.end)
                .bind(q.r#type.unwrap_or(0))
                .bind(q.model_name.as_deref().unwrap_or_default())
                .bind(q.token_name.as_deref().unwrap_or_default())
                .bind(q.group.as_deref().unwrap_or_default())
                .bind(q.request_id.as_deref().unwrap_or_default())
                .execute(&mut *tx)
                .await?;
            loop {
                let rows = sqlx::query("FETCH FORWARD 64 FROM lmm_usage_reader")
                    .fetch_all(&mut *tx)
                    .await?;
                let count = rows.len();
                let requests = validate_usage_batch(&mut tx, rows).await?;
                let mut details = log_details::load(&mut tx, &requests, administrator).await?;
                for r in requests {
                    let detail = details.remove(&r.id).ok_or(Error::Storage)?;
                    if !q.matches(&r, &detail) {
                        continue;
                    }
                    add(&mut total, 1)?;
                    // Validate every selected request, including the other pages.
                    summary.include(&r, now, detail.request_result(&r))?;
                    performance.include(&detail)?;
                    if let Some(csv) = &mut csv {
                        csv.include_with_details(&r, &detail)?;
                    }
                    match projection {
                        Projection::Logs
                        | Projection::AdministratorLogs
                        | Projection::Request
                        | Projection::AdministratorRequest
                            if total > f.offset && total <= f.offset + f.size =>
                        {
                            let mut item = detail.project(&r, administrator);
                            if projection.detail() {
                                item["settlement_timeline"] =
                                    settlement_timeline::read(&mut tx, &r, now).await?;
                            }
                            if !ids.insert(presentation_id(&r.id)) {
                                return Err(Error::Collision);
                            }
                            items.push(item);
                        }
                        Projection::Data | Projection::AdministratorData if r.settled() => {
                            let key = (
                                r.user,
                                r.at / 3600 * 3600,
                                r.price.model.clone(),
                                r.payer_kind.clone(),
                                r.subscription(),
                                r.sponsored,
                            );
                            let bucket = buckets.entry(key).or_default();
                            bucket.amounts.accumulate(r.amounts)?;
                            bucket.has_images |= r.price.image.is_some();
                            bucket.has_tools |= r.price.tool.is_some();
                            bucket.has_request_price |= r.price.text_request.is_some();
                            bucket.has_grounding |= r.price.grounding.is_some();
                            bucket.has_text |= r.measured_text();
                            bucket.has_session_sources |= matches!(
                                r.credential_source,
                                "drawing_session" | "assistant_session"
                            );
                            if let Some(image) = r.usage.image {
                                add(&mut bucket.image_count, i64::from(image.output_images))?;
                            }
                            if let Some(tool) = r.usage.tool {
                                add(
                                    &mut bucket.tool_requests,
                                    i64::from(tool.successful_requests),
                                )?;
                            }
                            if let Some(text) = r.usage.text_request {
                                add(
                                    &mut bucket.completed_requests,
                                    i64::from(text.completed_requests()),
                                )?;
                            }
                            if let Some(grounding) = r.usage.grounding {
                                add(
                                    &mut bucket.grounded_requests,
                                    i64::from(grounding.grounded_requests),
                                )?;
                            }
                            add(&mut bucket.tokens, r.usage.input + r.usage.output)?;
                            add(&mut bucket.count, 1)?;
                            if buckets.len() > MAX_BUCKETS {
                                return Err(Error::TooManyBuckets);
                            }
                        }
                        _ => (),
                    }
                }
                if count < 64 {
                    break;
                }
            }
            sqlx::query("CLOSE lmm_usage_reader")
                .execute(&mut *tx)
                .await?;
        }
        if let Some(csv) = csv {
            tx.commit().await?;
            return Ok(ReadOutput::Csv(csv.finish()?));
        }
        if administrator {
            log_details::attach_channel_names(&mut tx, &mut items).await?;
        }
        let mut result = match projection {
            Projection::Logs | Projection::AdministratorLogs => {
                json!({"items":items,"total":total,"page":f.page,"page_size":f.size})
            }
            Projection::Stats | Projection::AdministratorStats => {
                let mut result = summary.project();
                performance.project(&mut result);
                result["window_start"] = json!(f.start);
                let rate_end = f.end.min(now);
                result["window_end"] = json!(rate_end);
                result["rate_basis"] = json!("selected_window");
                let seconds = (rate_end - f.start + 1).max(1) as f64;
                result["requests_per_minute"] = json!(summary.total_count as f64 * 60.0 / seconds);
                result["tokens_per_minute"] = json!(summary.tokens as f64 * 60.0 / seconds);
                if administrator {
                    result["usage_scope"] = json!("administrator_all_accounts");
                }
                result
            }
            Projection::Request | Projection::AdministratorRequest => {
                items.into_iter().next().ok_or(Error::NotFound)?
            }
            Projection::Export | Projection::AdministratorExport => {
                unreachable!("CSV returned above")
            }
            Projection::Data | Projection::AdministratorData => {
                // Native buckets keep the actor, funding split and exact net credits.
                // @context-fold begin native-usage-data-buckets
                let mut data = Vec::new();
                for ((user, at, model, payer_kind, subscription, sponsored), bucket) in buckets {
                    let mut item = json!({"user_id":user,"model_name":model,"created_at":at,"token_used":bucket.has_text.then_some(bucket.tokens),
                        "output_image_count":bucket.image_count,"token_count_scope":"settled_text_requests",
                        "tool_requests":bucket.has_tools.then_some(bucket.tool_requests),
                        "completed_requests":bucket.has_request_price.then_some(bucket.completed_requests),
                        "grounded_requests":bucket.has_grounding.then_some(bucket.grounded_requests),
                        "platform_sponsored":sponsored,
                        "count":bucket.count,"payer_kind":payer_kind,"subscription_funded":subscription,"usage_scope":if administrator {"administrator_all_accounts"}else if bucket.has_session_sources {"actor_personal_usage"}else{"actor_personal_key"},"settlement_scope":"settled_requests"});
                    bucket.amounts.project(&mut item);
                    data.push(item);
                }
                // Imported legacy hourly aggregates have no token, request or
                // type facts; those filters select native receipts only.
                if q.token_name.as_deref().unwrap_or_default().is_empty()
                    && q.request_id.as_deref().unwrap_or_default().is_empty()
                    && matches!(q.r#type.unwrap_or(0), 0 | 2)
                    && q.status.as_deref().unwrap_or_default().is_empty()
                    && q.http_status.is_none()
                    && q.request_result.is_none()
                    && q.settlement_status.is_none()
                    && q.channel.unwrap_or(0) == 0
                    && q.upstream_request_id
                        .as_deref()
                        .unwrap_or_default()
                        .is_empty()
                    && q.min_duration_ms.is_none()
                    && q.max_duration_ms.is_none()
                {
                    let legacy = crate::history_read::quota_aggregates::buckets(
                        &mut tx,
                        &crate::history_read::quota_aggregates::Selection {
                            start: f.start,
                            end: f.end,
                            user: selected_user,
                            owner_account: (!administrator).then_some(owner),
                            model_name: q.model_name.as_deref().unwrap_or_default(),
                            group: q.group.as_deref().unwrap_or_default(),
                            usage_scope: if administrator {
                                "administrator_all_accounts"
                            } else {
                                "actor_personal_usage"
                            },
                        },
                    )
                    .await?
                    .ok_or(Error::TooManyBuckets)?;
                    data.extend(legacy);
                }
                json!(data)
                // @context-fold end native-usage-data-buckets
            }
        };
        tx.commit().await?;
        // Release the native transaction before consulting the optional archive.
        if matches!(projection, Projection::Logs)
            && crate::history_read::HistoryStore::personal_archive_unmapped(
                &self.pool,
                actor.user_id,
                owner,
            )
            .await
        {
            result["history_unmapped"] = json!(true);
        }
        Ok(ReadOutput::Json(result))
    }
}

pub fn router(store: UsageStore) -> Router {
    Router::new()
        .route("/core/v1/usage/admin/logs", get(administrator_logs))
        .route("/core/v1/usage/admin/stats", get(administrator_stats))
        .route("/core/v1/usage/admin/request", get(administrator_request))
        .route("/core/v1/usage/self/request", get(self_request))
        .route("/core/v1/usage/admin/export.csv", get(administrator_export))
        .route("/core/v1/usage/self/export.csv", get(self_export))
        .route("/api/log/self", get(logs))
        .route("/api/log/self/stat", get(stats))
        .route("/api/data/self", get(data))
        .route("/api/data", get(administrator_data))
        .route("/api/data/", get(administrator_data))
        .with_state(store)
        .layer(middleware::from_fn(no_store))
}
async fn no_store(request: Request, next: Next) -> Response {
    let mut response = if request.uri().query().is_some_and(|q| q.len() > 4096) {
        (StatusCode::BAD_REQUEST, Json(json!({"success":false,"code":"USAGE_INVALID","message":"Usage query exceeds 4096 bytes"}))).into_response()
    } else {
        next.run(request).await
    };
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}
async fn respond(
    store: UsageStore,
    headers: HeaderMap,
    query: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
    projection: Projection,
) -> Response {
    let administrator = projection.administrator();
    let result = async {
        if headers.get_all(header::AUTHORIZATION).iter().count() != 1 {
            return Err(IdentityError::Unauthorized.into());
        }
        let (scheme, secret) = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split_once(' '))
            .ok_or(Error::Identity(IdentityError::Unauthorized))?;
        if !scheme.eq_ignore_ascii_case("Bearer") || secret.is_empty() {
            return Err(IdentityError::Unauthorized.into());
        }
        let Query(query) = query.map_err(|_| Error::Invalid)?;
        store.read(secret, query, projection).await
    }
    .await;
    match result {
        Ok(ReadOutput::Csv(bytes)) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"lmm-native-usage.csv\"",
                ),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            bytes,
        )
            .into_response(),
        Ok(ReadOutput::Json(data)) => {
            let mut response = json!({"success":true,"message":"","data":data});
            if administrator {
                response["availability"] = json!("partial");
                response["coverage"] = json!({
                    "source": "core_charging.requests",
                    "scope": "administrator_all_accounts",
                    "time_basis": "authorized_at",
                    "native_requests": true,
                    "historical_imports": matches!(projection, Projection::AdministratorData),
                    "complete": false
                });
            }
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(e) => {
            let (status, code, message) = match e {
                Error::Identity(IdentityError::Unauthorized) => (
                    StatusCode::UNAUTHORIZED,
                    "AUTH_UNAUTHORIZED",
                    "Authentication is required",
                ),
                Error::Identity(IdentityError::Forbidden) => (
                    StatusCode::FORBIDDEN,
                    "USAGE_FORBIDDEN",
                    "An authorized browser session is required",
                ),
                Error::Invalid => (
                    StatusCode::BAD_REQUEST,
                    "USAGE_INVALID",
                    "Invalid usage filters, pagination or time window",
                ),
                Error::Collision => (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "USAGE_ID_COLLISION",
                    "Log presentation identifiers collide",
                ),
                Error::TooManyBuckets => (
                    StatusCode::BAD_REQUEST,
                    "USAGE_WINDOW_TOO_DENSE",
                    "Use a smaller usage window or fewer receipts",
                ),
                Error::NotFound => (
                    StatusCode::NOT_FOUND,
                    "USAGE_NOT_FOUND",
                    "The request was not found",
                ),
                _ => (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "USAGE_UNAVAILABLE",
                    "Persisted usage is temporarily unavailable",
                ),
            };
            (
                status,
                Json(json!({"success":false,"code":code,"message":message})),
            )
                .into_response()
        }
    }
}
async fn logs(
    State(s): State<UsageStore>,
    h: HeaderMap,
    q: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    respond(s, h, q, Projection::Logs).await
}
async fn stats(
    State(s): State<UsageStore>,
    h: HeaderMap,
    q: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    respond(s, h, q, Projection::Stats).await
}
async fn data(
    State(s): State<UsageStore>,
    h: HeaderMap,
    q: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    respond(s, h, q, Projection::Data).await
}
async fn administrator_data(
    State(s): State<UsageStore>,
    h: HeaderMap,
    q: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    respond(s, h, q, Projection::AdministratorData).await
}

async fn administrator_logs(
    State(s): State<UsageStore>,
    h: HeaderMap,
    q: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    respond(s, h, q, Projection::AdministratorLogs).await
}
async fn administrator_stats(
    State(s): State<UsageStore>,
    h: HeaderMap,
    q: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    respond(s, h, q, Projection::AdministratorStats).await
}
async fn administrator_export(
    State(s): State<UsageStore>,
    h: HeaderMap,
    q: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    respond(s, h, q, Projection::AdministratorExport).await
}
async fn self_export(
    State(s): State<UsageStore>,
    h: HeaderMap,
    q: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    respond(s, h, q, Projection::Export).await
}
async fn administrator_request(
    State(s): State<UsageStore>,
    h: HeaderMap,
    q: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    respond(s, h, q, Projection::AdministratorRequest).await
}
async fn self_request(
    State(s): State<UsageStore>,
    h: HeaderMap,
    q: Result<Query<UsageQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    respond(s, h, q, Projection::Request).await
}

const MAX_OAUTH_ITEMS_BYTES: usize = 16 * 1024 * 1024;

fn oauth_item_bytes(current: usize, item: &Value) -> Result<usize, ()> {
    let next = current
        .checked_add(serde_json::to_vec(item).map_err(|_| ())?.len())
        .and_then(|n| n.checked_add(1))
        .ok_or(())?;
    (next <= MAX_OAUTH_ITEMS_BYTES).then_some(next).ok_or(())
}

/// Scoped OAuth-family activity from real immutable, source-checked ledger
/// receipts. The complete recent window is read in bounded batches; an oversized
/// response is unavailable, never partial success or a fabricated zero. No other family/user.
pub(crate) async fn read_oauth_usage(
    c: &mut sqlx::PgConnection,
    user: i64,
    account: i64,
    grant: &str,
) -> Result<Value, ()> {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&mut *c)
            .await
            .map_err(|_| ())?;
    let start = (now - DEFAULT_WINDOW).max(0);
    // This endpoint returns every item, rather than a page. Bound its serialized
    // item payload without silently truncating or retaining an unlimited result.
    let query = format!(
        "{} LIMIT 16",
        SELECT_REQUESTS.replace(
            "WHERE r.actor_user_id=$1",
            "WHERE r.oauth_family_id=$10 AND (r.authorized_at,r.id)<($11,$12) AND r.actor_user_id=$1",
        )
    );
    let mut summary = Summary::default();
    let mut items = Vec::new();
    let mut encoded_bytes = 0usize;
    let mut after_at = i64::MAX;
    let mut after_id = String::new();
    loop {
        // One bounded SQL statement at a time: server-side statement timeout
        // does not include CPU time validating or serializing earlier batches.
        // The caller holds one REPEATABLE READ transaction for every batch.
        let rows = sqlx::query(sqlx::AssertSqlSafe::<&str>(&query))
            .bind(user)
            .bind(account)
            .bind(start)
            .bind(now)
            .bind(0i16)
            .bind("")
            .bind("")
            .bind("")
            .bind("")
            .bind(grant)
            .bind(after_at)
            .bind(&after_id)
            .fetch_all(&mut *c)
            .await
            .map_err(|_| ())?;
        let count = rows.len();
        for request in validate_usage_batch(c, rows).await.map_err(|_| ())? {
            after_at = request.at;
            after_id.clone_from(&request.id);
            if request.oauth_source.as_ref().is_none_or(|source| {
                source.grant_id() != grant
                    || source.user_id() != user
                    || source.personal_account_id() != account
            }) {
                return Err(());
            }
            summary
                .include(
                    &request,
                    now,
                    log_details::LogDetails::default().request_result(&request),
                )
                .map_err(|_| ())?;
            let item = request.log();
            encoded_bytes = oauth_item_bytes(encoded_bytes, &item)?;
            items.push(item);
        }
        if count < 16 {
            break;
        }
    }
    Ok(
        json!({"schema_version":1,"usage_scope":"oauth_family","start_timestamp":start,"end_timestamp":now,"items":items,"summary":summary.project()}),
    )
}

/// Assistant projection over the same fully validated native-key/OAuth receipts
/// as the Web usage views. It exposes aggregates only and fails on malformed,
/// duplicate or over-dense evidence. Imported history is explicitly separate.
pub(crate) async fn assistant_summary_in_transaction(
    c: &mut sqlx::PgConnection,
    context: &crate::assistant_tools_core::context::VerifiedToolContext,
    input: &crate::assistant_tools_core::account::UsageSummaryArgs,
) -> Result<Value, crate::assistant_tools_core::Error> {
    use crate::assistant_tools_core::{
        Error as E,
        account::{self, UserTarget},
    };
    let actor = context.revalidate(c).await?;
    let target = account::target(
        c,
        &actor,
        &UserTarget {
            user_id: input.user_id,
            identifier: input.identifier.clone(),
        },
    )
    .await?;
    let owner: i64 =
        sqlx::query_scalar("SELECT personal_account_id FROM core_identity.users WHERE id=$1")
            .bind(target)
            .fetch_one(&mut *c)
            .await?;
    let days = input.days.unwrap_or(30);
    if !(1..=90).contains(&days) {
        return Err(E::Invalid);
    }
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM transaction_timestamp()))::bigint")
            .fetch_one(&mut *c)
            .await?;
    let start = now - days * 86400;
    #[derive(Default)]
    struct Aggregate {
        requests: i64,
        input: i64,
        output: i64,
        amounts: Amounts,
    }
    fn include(a: &mut Aggregate, r: &ValidatedRequest) -> Result<(), E> {
        add(&mut a.requests, 1).map_err(|_| E::Unavailable)?;
        add(&mut a.input, r.usage.input).map_err(|_| E::Unavailable)?;
        add(&mut a.output, r.usage.output).map_err(|_| E::Unavailable)?;
        let mut tokens = a.input;
        add(&mut tokens, a.output).map_err(|_| E::Unavailable)?;
        a.amounts.accumulate(r.amounts).map_err(|_| E::Unavailable)
    }
    fn project(name: Option<&str>, a: &Aggregate) -> Value {
        let mut v = json!({"requests":a.requests,"prompt_tokens":a.input,"completion_tokens":a.output,"total_tokens":a.input+a.output,"quota":a.amounts.net(),"cost_usd":usd(a.amounts.net()),"gross_settled_credits":a.amounts.gross,"refunded_credits":a.amounts.refunded});
        if let Some(name) = name {
            v["name"] = json!(name)
        }
        v
    }
    let mut total = Aggregate::default();
    let mut models: BTreeMap<String, Aggregate> = BTreeMap::new();
    let mut groups: BTreeMap<String, Aggregate> = BTreeMap::new();
    let mut previous_id: Option<String> = None;
    let mut count = 0usize;
    let mut pending = 0_i64;
    let sql = format!(
        "DECLARE lmm_assistant_usage_reader NO SCROLL CURSOR FOR {}",
        SELECT_REQUESTS.replace(
            "WHERE r.actor_user_id=$1",
            "WHERE r.assistant_grant_id IS NULL AND r.actor_user_id=$1",
        )
    );
    {
        sqlx::query(sqlx::AssertSqlSafe::<&str>(&sql))
            .bind(target)
            .bind(owner)
            .bind(start)
            .bind(now)
            .bind(0_i16)
            .bind("")
            .bind("")
            .bind("")
            .bind("")
            .execute(&mut *c)
            .await?;
        loop {
            let rows = sqlx::query("FETCH FORWARD 64 FROM lmm_assistant_usage_reader")
                .fetch_all(&mut *c)
                .await?;
            let batch_count = rows.len();
            for r in validate_usage_batch(c, rows)
                .await
                .map_err(|_| E::Unavailable)?
            {
                count = count.checked_add(1).ok_or(E::Unavailable)?;
                // Rows are ordered by immutable (authorized_at, id), and request id
                // is unique. Any duplicate caused by a join is therefore adjacent;
                // detect it without retaining every ID in a large result.
                if previous_id.as_deref() == Some(r.id.as_str()) {
                    return Err(E::Unavailable);
                }
                previous_id = Some(r.id.clone());
                if r.held() {
                    add(&mut pending, 1).map_err(|_| E::Unavailable)?;
                }
                if !r.settled() || r.outcome.as_deref() != Some("completed") {
                    continue;
                }
                include(&mut total, &r)?;
                include(models.entry(r.price.model.clone()).or_default(), &r)?;
                include(groups.entry(r.price.group.clone()).or_default(), &r)?;
                if models.len() > MAX_BUCKETS || groups.len() > MAX_BUCKETS {
                    return Err(E::Unavailable);
                }
            }
            if batch_count < 64 {
                break;
            }
        }
        sqlx::query("CLOSE lmm_assistant_usage_reader")
            .execute(&mut *c)
            .await?;
    }
    fn breakdown(map: &BTreeMap<String, Aggregate>) -> Vec<Value> {
        let mut rows: Vec<_> = map.iter().collect();
        rows.sort_by(|(an, a), (bn, b)| b.amounts.net().cmp(&a.amounts.net()).then(an.cmp(bn)));
        rows.into_iter()
            .take(20)
            .map(|(name, a)| project(Some(name), a))
            .collect()
    }
    let mut summary = project(None, &total);
    summary["start_timestamp"] = json!(start);
    summary["end_timestamp"] = json!(now);
    summary["models"] = json!(breakdown(&models));
    summary["groups"] = json!(breakdown(&groups));
    Ok(
        json!({"ok":true,"scope":if target==actor.user{"self"}else{"administrator_target"},"target_user_id":target,"days":days,"source":"consume logs","summary":summary,"raw_logs":false,"incomplete_native_requests":pending,"cost_usd_encoding":"decimal_string","coverage":{"native_personal_key_and_oauth":true,"historical_imports":false,"assistant_model_calls":false,"native_requests_validated":count,"breakdown_limit":20}}),
    )
}

#[cfg(test)]
mod index_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recent_window_is_open_at_sixty_seconds_and_closed_at_now() {
        let now = 1_700_000_000;
        assert!(!recent(now - 60, now));
        assert!(recent(now - 59, now));
        assert!(recent(now, now));
        assert!(!recent(now + 1, now));
    }
    #[test]
    fn safe_projection_integers_and_aggregate_overflow_are_rejected() {
        assert!(safe(JS_SAFE).is_ok());
        assert!(safe(JS_SAFE + 1).is_err());
        assert!(safe(-1).is_err());
        let mut total = JS_SAFE;
        assert!(add(&mut total, 1).is_err());
        let mut total = i64::MAX;
        assert!(add(&mut total, 1).is_err());
    }
    #[test]
    fn oauth_item_payload_limit_includes_json_and_separator() {
        let item = json!({"value":"synthetic"});
        let bytes = serde_json::to_vec(&item).unwrap().len() + 1;
        assert_eq!(
            oauth_item_bytes(MAX_OAUTH_ITEMS_BYTES - bytes, &item),
            Ok(MAX_OAUTH_ITEMS_BYTES)
        );
        assert!(oauth_item_bytes(MAX_OAUTH_ITEMS_BYTES - bytes + 1, &item).is_err());
        assert!(oauth_item_bytes(usize::MAX, &item).is_err());
    }
    #[test]
    fn exact_usd_and_presentation_only_ids() {
        assert_eq!(usd(1), "0.000002");
        assert_eq!(usd(500_000), "1.000000");
        assert_eq!(usd(i64::MAX), "18446744073709.551614");
        for id in ["one", "two"] {
            assert!((1..(1 << 52)).contains(&presentation_id(id)));
        }
        assert_eq!(presentation_id("one"), presentation_id("one"));
    }
}

#[cfg(test)]
mod export_tests;
