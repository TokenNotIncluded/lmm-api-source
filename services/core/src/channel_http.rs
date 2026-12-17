//! Administrator-only channel reads from the same published snapshot as relay.
//! Standard channel projections exclude endpoints and credential references.
//! Sensitive configuration reads require the existing sensitive-write permission.
//! Mutations use the durable control plane when installed by the host.

mod control;
mod pricing_snapshot;
mod sorting;
pub use control::assistant_settings::router as assistant_model_settings;
pub use control::{ManagedChannels, ManagementError};
pub const SCHEMA: &str = include_str!("../schema/channel_control.sql");
pub const VAULT_SCHEMA: &str = include_str!("../schema/channel_vault.sql");
pub const OBSERVATIONS_SCHEMA: &str = include_str!("../schema/channel_observations.sql");
pub const ACCOUNTING_SCHEMA: &str = include_str!("../schema/channel_accounting.sql");

use std::{collections::BTreeSet, sync::Arc};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{any, get},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};

use crate::{
    accounts::AccountKind,
    history_read::{HistoryError, HistoryStore},
    identity::{self, CredentialKind, permissions},
    routing::{Protocol, RoutingConfig},
};

#[derive(Clone)]
struct ChannelState {
    identity: HistoryStore,
    routing: Arc<crate::routing::Router>,
    management: Option<Arc<ManagedChannels>>,
}

/// Pass `gateway.dashboard_routing()` so publication updates appear on each read.
pub fn router(pool: PgPool, routing: Arc<crate::routing::Router>) -> Router {
    routes(ChannelState {
        identity: HistoryStore::new(pool),
        routing,
        management: None,
    })
}

/// Enable only after the host has recovered the durable publication.
pub fn managed_router(pool: PgPool, management: ManagedChannels) -> Router {
    let management = Arc::new(management);
    management.bind_gateway();
    routes(ChannelState {
        identity: HistoryStore::new(pool),
        routing: management.routing(),
        management: Some(management),
    })
}

fn routes(state: ChannelState) -> Router {
    Router::new()
        .route("/api/channel", get(list).post(unsupported))
        .route("/api/channel/", get(list).put(unsupported))
        .route("/api/channel/search", get(list))
        .route("/api/channel/ops", get(ops))
        .route(
            "/core/v1/admin/routing/channel-affinity/cache",
            get(control::affinity::stats).delete(control::affinity::clear),
        )
        .route(
            "/api/option/channel_affinity_cache",
            get(control::affinity::stats).delete(control::affinity::clear),
        )
        .route(
            "/core/v1/admin/routing/pricing-source-snapshot",
            get(pricing_snapshot::read),
        )
        .route("/api/channel/{id}", get(detail).delete(control::remove))
        .route(
            "/api/channel/{id}/status",
            axum::routing::put(control::status),
        )
        .route("/api/channel/{id}/key", any(unsupported))
        .route("/api/channel/test/{id}", get(control::probe))
        .route(
            "/api/channel/update_balance/{id}",
            get(control::balance::legacy),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}/usage",
            get(control::accounting::usage),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}/counters",
            get(control::accounting::counters),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}/balance",
            get(control::balance::native),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}/balance-config",
            axum::routing::put(control::balance::configure),
        )
        .route("/api/channel/fetch_models/{id}", get(control::fetch_models))
        .route(
            "/core/v1/admin/routing/channels/catalog/preview",
            axum::routing::post(control::catalog::preview_channel_catalog),
        )
        .route(
            "/api/channel/copy/{id}",
            axum::routing::post(control::copy::legacy),
        )
        .route(
            "/api/channel/status/batch",
            axum::routing::put(control::batch_status),
        )
        .route(
            "/api/channel/batch/tag",
            axum::routing::post(control::tags::batch),
        )
        .route("/api/channel/multi_key/manage", any(unsupported))
        .route("/api/channel/{id}/codex/{*operation}", any(unsupported))
        .route(
            "/core/v1/admin/routing/prices",
            get(control::prices).put(control::publish_prices),
        )
        .route(
            "/core/v1/admin/routing/prices/preview",
            axum::routing::post(control::preview_prices),
        )
        .route(
            "/core/v1/admin/routing/prices/drafts",
            get(control::price_drafts::list),
        )
        .route(
            "/core/v1/admin/routing/prices/drafts/{id}",
            axum::routing::put(control::price_drafts::save).delete(control::price_drafts::remove),
        )
        .route(
            "/core/v1/admin/routing/prices/drafts/{id}/preview",
            axum::routing::post(control::price_drafts::preview),
        )
        .route(
            "/core/v1/admin/routing/prices/drafts/{id}/publish",
            axum::routing::post(control::price_drafts::publish),
        )
        .route(
            "/core/v1/admin/routing/configuration",
            get(control::configuration::read).put(control::configuration::publish),
        )
        .route(
            "/core/v1/admin/routing/groups",
            axum::routing::put(control::groups::publish),
        )
        .route(
            "/core/v1/admin/routing/groups/preview",
            axum::routing::post(control::groups::preview),
        )
        .route(
            "/core/v1/admin/routing/configuration/preview",
            axum::routing::post(control::configuration::preview),
        )
        .route(
            "/core/v1/admin/routing/channels",
            axum::routing::post(control::configuration::create),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}",
            axum::routing::put(control::configuration::update).delete(control::remove),
        )
        .route(
            "/core/v1/admin/routing/channels/batch/configuration",
            axum::routing::put(control::batch::configure),
        )
        .route(
            "/core/v1/admin/routing/channels/batch/tag",
            axum::routing::post(control::tags::native_batch),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}/copy",
            axum::routing::post(control::copy::native),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}/keys",
            get(control::configuration::keys).post(control::configuration::change_key),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}/models/prices/preview",
            axum::routing::post(control::observations::price_preview),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}/models/auto-sync",
            axum::routing::put(control::auto_sync::configure),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}/models/synchronize",
            axum::routing::post(control::catalog::synchronize_models),
        )
        .route(
            "/core/v1/admin/routing/vendors",
            get(control::catalog::vendors).post(control::catalog::create_vendor),
        )
        .route(
            "/core/v1/admin/routing/vendors/{id}",
            axum::routing::put(control::catalog::update_vendor)
                .delete(control::catalog::remove_vendor),
        )
        .route(
            "/core/v1/admin/routing/models",
            get(control::catalog::models).post(control::catalog::create_model),
        )
        .route(
            "/core/v1/admin/routing/models/{id}",
            axum::routing::put(control::catalog::update_model)
                .delete(control::catalog::remove_model),
        )
        .route(
            "/core/v1/admin/routing/channels/{id}/models/pending",
            axum::routing::put(control::catalog::save_pending),
        )
        .route(
            "/core/v1/admin/routing/models/preview",
            axum::routing::post(control::catalog::preview_model),
        )
        .with_state(state)
        .layer(middleware::from_fn(no_store))
}

#[derive(Default, Deserialize)]
struct Params {
    p: Option<usize>,
    page_size: Option<usize>,
    keyword: Option<String>,
    group: Option<String>,
    model: Option<String>,
    status: Option<String>,
    protocol: Option<Protocol>,
    #[serde(rename = "type")]
    channel_type: Option<u16>,
    sort_by: Option<String>,
    sort_order: Option<String>,
    #[serde(alias = "balance_unit")]
    sort_unit: Option<String>,
    snapshot_digest: Option<String>,
    statistics: Option<bool>,
    id_sort: Option<bool>,
    tag_mode: Option<bool>,
}

/// Explicit allowlist: never serialize UpstreamConfig or ReleaseDocument.
#[derive(Serialize)]
struct Channel {
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    statistics: Option<control::observations::Statistics>,
    id: u64,
    name: String,
    tag: Option<String>,
    name_source: &'static str,
    #[serde(rename = "type")]
    channel_type: u16,
    type_source: &'static str,
    protocol: Protocol,
    status: u8,
    models: String,
    group: String,
    priority: Option<u16>,
    read_only: bool,
    metadata_source: &'static str,
}

fn channels(config: &RoutingConfig) -> Vec<Channel> {
    // Only explicitly selected, non-secret routing fields enter the response.
    // @context-fold begin channel-snapshot-projection
    config
        .upstreams
        .iter()
        .map(|upstream| {
            let mut models = BTreeSet::new();
            let mut groups = BTreeSet::new();
            let mut priority = None;
            for route in &config.routes {
                if !route.enabled
                    || !config
                        .groups
                        .iter()
                        .any(|group| group.enabled && group.name == route.group)
                {
                    continue;
                }
                for target in &route.targets {
                    if target.upstream_id == upstream.id && target.enabled {
                        models.insert(route.model.as_str());
                        groups.insert(route.group.as_str());
                        priority =
                            Some(priority.map_or(target.priority, |current: u16| {
                                current.min(target.priority)
                            }));
                    }
                }
            }
            Channel {
                statistics: None,
                id: upstream.id,
                name: format!("Channel {}", upstream.id),
                name_source: "generated_from_upstream_id",
                channel_type: match upstream.protocol {
                    Protocol::OpenAiChat | Protocol::OpenAiResponses => 1,
                    Protocol::AnthropicMessages => 14,
                    Protocol::Gemini => 24,
                    Protocol::SystemOne
                    | Protocol::OpenAiEmbeddings
                    | Protocol::JinaRerank
                    | Protocol::DeepSeekSearch
                    | Protocol::DeepSeekFetch => 0,
                },
                type_source: "derived_from_protocol_not_legacy_provider",
                protocol: upstream.protocol,
                status: if upstream.enabled { 1 } else { 2 },
                tag: None,
                models: models.into_iter().collect::<Vec<_>>().join(","),
                group: groups.into_iter().collect::<Vec<_>>().join(","),
                priority,
                read_only: true,
                metadata_source: "active_routing_snapshot",
            }
        })
        .collect()
    // @context-fold end channel-snapshot-projection
}

#[cfg(test)]
fn page(config: &RoutingConfig, params: Params) -> Result<Value, &'static str> {
    page_with_names(config, params, &std::collections::BTreeMap::new())
}
#[cfg(test)]
fn page_with_names(
    config: &RoutingConfig,
    params: Params,
    names: &std::collections::BTreeMap<u64, String>,
) -> Result<Value, &'static str> {
    page_with_statistics(
        config,
        params,
        names,
        &std::collections::BTreeMap::new(),
        std::collections::BTreeMap::new(),
    )
}

fn page_with_statistics(
    config: &RoutingConfig,
    params: Params,
    names: &std::collections::BTreeMap<u64, String>,
    tags: &std::collections::BTreeMap<u64, String>,
    mut statistics: std::collections::BTreeMap<u64, control::observations::Statistics>,
) -> Result<Value, &'static str> {
    let extended = params.statistics == Some(true)
        || params.snapshot_digest.is_some()
        || matches!(
            params.sort_by.as_deref(),
            Some("lifetime" | "balance" | "response_time" | "test_time")
        );
    let current_page = params.p.unwrap_or(1);
    let page_size = params.page_size.unwrap_or(10);
    if current_page == 0 || !(1..=1000).contains(&page_size) {
        return Err("Invalid channel pagination");
    }
    let sort_by = params.sort_by.as_deref().unwrap_or("id");
    if !matches!(
        sort_by,
        "id" | "name" | "priority" | "lifetime" | "balance" | "response_time" | "test_time"
    ) {
        return Err("Invalid channel sort field");
    }
    if sort_by == "balance"
        && params.sort_unit.as_deref().is_none_or(|unit| {
            unit.is_empty()
                || unit.trim() != unit
                || unit.chars().count() > 32
                || unit.chars().any(char::is_control)
        })
    {
        return Err("Balance sorting requires an explicit provider unit");
    }
    let sort_order = params.sort_order.as_deref().unwrap_or("asc");
    if !matches!(sort_order, "asc" | "desc") {
        return Err("Invalid channel sort order");
    }
    let status = match params.status.as_deref().filter(|v| !v.is_empty()) {
        None | Some("0") | Some("all") => None,
        Some("1" | "enabled") => Some(1),
        Some("2" | "disabled") => Some(2),
        _ => return Err("Only configured enabled or disabled status is available"),
    };
    let mut items = channels(config);
    for channel in &mut items {
        channel.tag = tags.get(&channel.id).cloned();
        if extended {
            channel.statistics = Some(statistics.remove(&channel.id).unwrap_or_default());
        }
        if let Some(name) = names.get(&channel.id) {
            channel.name.clone_from(name);
            channel.name_source = "published_channel_configuration";
        }
    }
    let keyword = params
        .keyword
        .as_ref()
        .map(|keyword| keyword.to_lowercase());
    let endpoint_matches: std::collections::BTreeSet<_> = keyword
        .as_ref()
        .map(|keyword| {
            config
                .upstreams
                .iter()
                .filter(|upstream| upstream.endpoint.as_str().to_lowercase().contains(keyword))
                .map(|upstream| upstream.id)
                .collect()
        })
        .unwrap_or_default();
    items.retain(|channel| {
        keyword.as_ref().is_none_or(|keyword| {
            channel.name.to_lowercase().contains(keyword)
                || channel.id.to_string() == *keyword
                || channel.models.to_lowercase().contains(keyword)
                || channel
                    .tag
                    .as_ref()
                    .is_some_and(|tag| tag.to_lowercase().contains(keyword))
                || endpoint_matches.contains(&channel.id)
        }) && params.group.as_ref().is_none_or(|group| {
            group.is_empty() || channel.group.split(',').any(|value| value == group)
        }) && params.model.as_ref().is_none_or(|model| {
            model.is_empty() || channel.models.split(',').any(|value| value == model)
        }) && status.is_none_or(|status| channel.status == status)
            && params
                .protocol
                .is_none_or(|protocol| channel.protocol == protocol)
    });
    let mut type_counts = std::collections::BTreeMap::<u16, usize>::new();
    for channel in &items {
        *type_counts.entry(channel.channel_type).or_default() += 1;
    }
    items.retain(|channel| {
        params
            .channel_type
            .filter(|value| *value != 0)
            .is_none_or(|kind| channel.channel_type == kind)
    });
    let summary = extended.then(|| {
        let mut enabled = 0_usize;
        let mut successful = 0_usize;
        let mut failed = 0_usize;
        let mut untested = 0_usize;
        let mut slow_over_5000ms = 0_usize;
        let mut zero_balance = 0_usize;
        let mut unknown_balance = 0_usize;
        let mut response_samples = 0_usize;
        let mut response_sum = 0_i128;
        for channel in &items {
            enabled += usize::from(channel.status == 1);
            let statistics = channel.statistics.as_ref();
            match statistics
                .and_then(|value| value.catalog_observation.as_ref())
                .map(|probe| probe.result.as_str())
            {
                Some("success") => successful += 1,
                Some("failed") => failed += 1,
                _ => untested += 1,
            }
            if let Some(duration) = statistics.and_then(|value| value.response_time) {
                response_samples += 1;
                response_sum += i128::from(duration);
                slow_over_5000ms += usize::from(duration > 5000);
            }
            match statistics
                .and_then(|value| value.observation.as_ref())
                .and_then(|balance| balance.number)
            {
                Some(0.0) => zero_balance += 1,
                Some(_) => {}
                None => unknown_balance += 1,
            }
        }
        let average_response_time_ms =
            (response_samples > 0).then(|| (response_sum / response_samples as i128) as i64);
        json!({
            "scope": "filtered_channels_before_pagination",
            "total": items.len(),
            "enabled": enabled,
            "successful": successful,
            "failed": failed,
            "untested": untested,
            "slow_over_5000ms": slow_over_5000ms,
            "zero_balance": zero_balance,
            "unknown_balance": unknown_balance,
            "response_samples": response_samples,
            "average_response_time_ms": average_response_time_ms,
        })
    });
    let descending =
        sort_order == "desc" || (params.sort_order.is_none() && params.id_sort == Some(true));
    items.sort_by(|a, b| sorting::compare(a, b, sort_by, params.sort_unit.as_deref(), descending));
    let offset = current_page
        .checked_sub(1)
        .and_then(|page| page.checked_mul(page_size))
        .ok_or("Invalid channel pagination")?;
    let (total, items) = if params.tag_mode == Some(true) {
        let labels = items
            .iter()
            .filter_map(|channel| channel.tag.clone())
            .collect::<std::collections::BTreeSet<_>>();
        let total = labels.len();
        let selected = labels
            .into_iter()
            .skip(offset)
            .take(page_size)
            .collect::<std::collections::BTreeSet<_>>();
        items.retain(|channel| {
            channel
                .tag
                .as_ref()
                .is_some_and(|tag| selected.contains(tag))
        });
        items.sort_by(|a, b| a.tag.cmp(&b.tag));
        (total, items)
    } else {
        (
            items.len(),
            items
                .into_iter()
                .skip(offset)
                .take(page_size)
                .collect::<Vec<_>>(),
        )
    };
    Ok(json!({
        "success": true,
        "data": {
            "items": items,
            "total": total,
            "summary": summary,
            "page": current_page,
            "page_size": page_size,
            "type_counts": type_counts,
            "read_only": true,
            "config_version": config.version,
            "status_source": "configured_enabled_flag",
            "statistics_scope": if extended { Some("channel_display_v1") } else { None },
            "probe_scope": if extended { Some("model_catalog") } else { None },
            "inference_tested": false,
            "sort_unit": params.sort_unit,
            "unavailable_fields": if extended { vec!["legacy_name", "legacy_type", "used_quota"] } else { vec!["legacy_name", "legacy_type", "balance", "used_quota", "response_time", "test_time"] }
        }
    }))
}

async fn admit(state: &ChannelState, headers: &HeaderMap) -> Result<(), HistoryError> {
    authorized_read_snapshot(state, headers)
        .await?
        .commit()
        .await?;
    Ok(())
}

async fn authorized_read_snapshot<'a>(
    state: &'a ChannelState,
    headers: &HeaderMap,
) -> Result<sqlx::Transaction<'a, sqlx::Postgres>, HistoryError> {
    if headers.get_all(header::AUTHORIZATION).iter().count() != 1 {
        return Err(HistoryError::Unauthorized);
    }
    let secret = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, secret)| scheme.eq_ignore_ascii_case("Bearer") && !secret.is_empty())
        .map(|(_, secret)| secret)
        .ok_or(HistoryError::Unauthorized)?;
    let mut tx = state.identity.read_snapshot().await?;
    let principal = identity::authenticate_readonly_in_transaction(&mut tx, secret).await?;
    authorize_action(&mut tx, &principal, permissions::Action::ChannelRead).await?;
    Ok(tx)
}

async fn authorize_action(
    tx: &mut sqlx::PgConnection,
    principal: &identity::Principal,
    action: permissions::Action,
) -> Result<(), HistoryError> {
    if principal.credential_kind != CredentialKind::Session
        || principal.owner.kind != AccountKind::Personal
        || principal.owner.id != principal.user_id
    {
        return Err(HistoryError::Forbidden);
    }
    let row = sqlx::query(
        "SELECT u.platform_role,u.personal_account_id,u.auth_version,u.active, \
         a.active AS account_active,c.user_version \
         FROM core_identity.users u \
         JOIN core_identity.accounts a ON a.id=u.personal_account_id \
         JOIN core_identity.credentials c ON c.id=$2 AND c.user_id=u.id \
         WHERE u.id=$1",
    )
    .bind(principal.user_id)
    .bind(principal.credential_id)
    .fetch_one(&mut *tx)
    .await?;
    let role = match row.try_get::<String, _>("platform_role")?.as_str() {
        "admin" => permissions::PlatformRole::Admin,
        "superadmin" => permissions::PlatformRole::Root,
        _ => return Err(HistoryError::Forbidden),
    };
    let imported = permissions::has_privileged_import_facts(&mut *tx, principal.user_id)
        .await
        .map_err(|_| HistoryError::Unavailable)?;
    let policy = match permissions::load_complete_policy(&mut *tx, principal.user_id).await {
        Ok(policy) => Some(policy),
        // Match the existing native-admin baseline: ChannelRead is a default
        // admin action. Imported privileged identities never use this fallback.
        Err(permissions::PolicyLoadError::Missing) if !imported => None,
        Err(permissions::PolicyLoadError::Storage) => return Err(HistoryError::Unavailable),
        Err(_) => return Err(HistoryError::Forbidden),
    };
    if let Some(policy) = &policy {
        let decision = permissions::decide(
            &permissions::Actor {
                user_id: principal.user_id,
                personal_account_id: row.try_get("personal_account_id")?,
                role,
                credential: permissions::Credential::Session,
                active: row.try_get("active")?,
                account_active: row.try_get("account_active")?,
                auth_version: row.try_get("auth_version")?,
                credential_auth_version: row.try_get("user_version")?,
            },
            &policy.as_policy(),
            action,
            permissions::Scope::Platform(permissions::PlatformResource::Channel),
            None,
        );
        if !decision.allowed() {
            return Err(HistoryError::Forbidden);
        }
    } else if !permissions::catalog_decision(role, &[], action).allowed() {
        return Err(HistoryError::Forbidden);
    }
    Ok(())
}

fn auth_error(error: HistoryError) -> Response {
    let (status, code, message) = match error {
        HistoryError::Unauthorized => (
            StatusCode::UNAUTHORIZED,
            "AUTH_UNAUTHORIZED",
            "Authentication is required",
        ),
        HistoryError::Forbidden => (
            StatusCode::FORBIDDEN,
            "CHANNEL_FORBIDDEN",
            "Channel read permission is required",
        ),
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            "CHANNEL_READ_UNAVAILABLE",
            "Channel read authentication is unavailable",
        ),
    };
    error_response(status, code, message)
}

fn error_response(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(json!({"success": false, "code": code, "message": message})),
    )
        .into_response()
}

async fn list(
    State(state): State<ChannelState>,
    headers: HeaderMap,
    params: Result<Query<Params>, axum::extract::rejection::QueryRejection>,
) -> Response {
    if let Err(error) = admit(&state, &headers).await {
        return auth_error(error);
    }
    let params = match params {
        Ok(Query(params)) => params,
        Err(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "CHANNEL_QUERY_INVALID",
                "Invalid channel query",
            );
        }
    };
    if params.statistics == Some(true)
        || params.snapshot_digest.is_some()
        || matches!(
            params.sort_by.as_deref(),
            Some("lifetime" | "balance" | "response_time" | "test_time")
        )
    {
        return match control::observations::list(&state, &headers, params).await {
            Ok(value) => Json(value).into_response(),
            Err(error) => error.into_response(),
        };
    }
    if let Some(management) = &state.management
        && let Err(error) = management.synchronize().await
    {
        return control::Failure::from(error).into_response();
    }
    let document = match state.routing.catalog_document() {
        Ok(document) => document,
        Err(_) => {
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "CHANNEL_READ_UNAVAILABLE",
                "Active routing snapshot is unavailable",
            );
        }
    };
    let bindings = match state
        .management
        .as_ref()
        .map(|management| management.display_bindings(document.routing.version))
        .transpose()
    {
        Ok(bindings) => bindings.unwrap_or_default(),
        Err(error) => return control::Failure::from(error).into_response(),
    };
    match page_with_statistics(
        &document.routing,
        params,
        &bindings.names,
        &bindings.tags,
        std::collections::BTreeMap::new(),
    ) {
        Ok(mut value) => {
            value["data"]["pricing_version"] = json!(document.pricing.version);
            Json(value).into_response()
        }
        Err(message) => error_response(StatusCode::BAD_REQUEST, "CHANNEL_QUERY_INVALID", message),
    }
}

async fn detail(
    State(state): State<ChannelState>,
    headers: HeaderMap,
    Path(id): Path<u64>,
) -> Response {
    if let Err(error) = admit(&state, &headers).await {
        return auth_error(error);
    }
    if let Some(management) = &state.management
        && let Err(error) = management.synchronize().await
    {
        return control::Failure::from(error).into_response();
    }
    match state.routing.catalog_document() {
        Ok(document) => match channels(&document.routing)
            .into_iter()
            .find(|channel| channel.id == id)
        {
            Some(mut channel) => {
                if let Some(management) = &state.management {
                    match management.display_bindings(document.routing.version) {
                        Ok(bindings) => {
                            channel.tag = bindings.tags.get(&channel.id).cloned();
                            if let Some(name) = bindings.names.get(&channel.id) {
                                channel.name.clone_from(name);
                                channel.name_source = "published_channel_configuration";
                            }
                        }
                        Err(error) => return control::Failure::from(error).into_response(),
                    }
                }
                Json(json!({"success": true, "data": channel})).into_response()
            }
            None => error_response(
                StatusCode::NOT_FOUND,
                "CHANNEL_NOT_FOUND",
                "Channel does not exist in the active snapshot",
            ),
        },
        Err(_) => error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "CHANNEL_READ_UNAVAILABLE",
            "Active routing snapshot is unavailable",
        ),
    }
}

async fn ops(State(state): State<ChannelState>, headers: HeaderMap) -> Response {
    if let Err(error) = admit(&state, &headers).await {
        return auth_error(error);
    }
    Json(json!({
        "success": true,
        "data": {
            "read_only": true,
            "native_control": state.management.is_some(),
            "native_tags": state.management.is_some(),
            "native_configuration": state.management.is_some(),
            "native_catalog": state.management.is_some(),
            "native_secrets": state.management.as_ref().is_some_and(|management| management.secret_storage_enabled()),
            "bulk_key_import": state.management.as_ref().is_some_and(|management| management.secret_storage_enabled()),
            "status": state.management.is_some(),
            "remove": state.management.is_some(),
            "price_publish": state.management.is_some(),
            "catalog_probe": state.management.is_some(),
            "native_channel_usage": state.management.is_some(),
            "native_channel_counters": state.management.is_some(),
            "native_channel_lifetime": state.management.is_some(),
            "native_channel_observations": state.management.is_some(),
            "native_balance_probe": state.management.as_ref().is_some_and(|management| management.secret_storage_enabled()),
            "copy_preserve_counters": state.management.as_ref().is_some_and(|management| management.secret_storage_enabled()),
            "source": "active_routing_snapshot",
            "retry_times": null,
            "capabilities": {
                "list": true, "search": true, "read": true,
                "create": false, "update": false, "delete": false,
                "test": false, "balance": false, "fetch_models": false,
                "copy": state.management.as_ref().is_some_and(|management| management.secret_storage_enabled()), "key": false
            },
            "reason": "Channel writes require durable Core configuration publication"
        }
    }))
    .into_response()
}

async fn unsupported(State(state): State<ChannelState>, headers: HeaderMap) -> Response {
    if let Err(error) = admit(&state, &headers).await {
        return auth_error(error);
    }
    error_response(
        StatusCode::NOT_IMPLEMENTED,
        "CHANNEL_OPERATION_UNAVAILABLE",
        "This channel operation is unavailable; only snapshot reads are supported",
    )
}

async fn no_store(request: axum::extract::Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routing::{
        CredentialRef, FailoverPolicy, ModelGroup, ModelRoute, PayloadPolicy, PriceConfig,
        PriceRule, PriceSnapshot, RouteTarget, Speed, TokenRates, UpstreamConfig,
    };
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;

    pub(super) fn fixture() -> (RoutingConfig, PriceConfig) {
        let config = RoutingConfig {
            channel_overrides: Default::default(),
            global_model_policy: None,
            channel_affinity: None,
            routing_reliability: None,
            version: 1,
            groups: vec![ModelGroup {
                name: "default".into(),
                enabled: true,
            }],
            upstreams: (1..=21)
                .map(|id| UpstreamConfig {
                    id,
                    endpoint: "https://private-upstream.invalid/v1"
                        .to_owned()
                        .try_into()
                        .unwrap(),
                    protocol: Protocol::OpenAiChat,
                    credential: CredentialRef {
                        id: 999_000 + id,
                        revision: 53,
                    },
                    enabled: true,
                })
                .collect(),
            routes: vec![ModelRoute {
                id: 1,
                model: "model-a".into(),
                group: "default".into(),
                enabled: true,
                speeds: vec![Speed::Standard],
                targets: vec![RouteTarget {
                    id: 1,
                    upstream_id: 1,
                    upstream_model: "private-model-name".into(),
                    enabled: true,
                    priority: 3,
                    weight: 1,
                    speeds: vec![Speed::Standard],
                    client_protocols: None,
                    payload: PayloadPolicy::Adapt,
                    timeout_ms: 30000,
                }],
                failover: FailoverPolicy::default(),
            }],
            aliases: vec![],
        };
        let prices = PriceConfig {
            version: 1,
            rules: vec![PriceRule {
                rounding: None,
                billing_mode: crate::routing::BillingMode::Tokens,
                tiered: None,
                id: 1,
                model: "model-a".into(),
                group: "default".into(),
                speed: Speed::Standard,
                rates: TokenRates {
                    input: 1,
                    output: 2,
                    cache_read: 0,
                    cache_write: 0,
                    request: 0,
                },
                group_multiplier_ppm: 1_000_000,
                speed_multiplier_ppm: 1_000_000,
            }],
        };
        (config, prices)
    }

    pub(super) fn serving(
        config: RoutingConfig,
        prices: PriceConfig,
    ) -> Arc<crate::routing::Router> {
        Arc::new(
            crate::routing::Router::new(config, Arc::new(PriceSnapshot::compile(prices).unwrap()))
                .unwrap(),
        )
    }

    #[test]
    fn lists_21_unique_upstreams_and_projects_only_safe_metadata() {
        let (config, _) = fixture();
        let value = page(
            &config,
            Params {
                page_size: Some(100),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(value["data"]["total"], 21);
        let rows = value["data"]["items"].as_array().unwrap();
        assert_eq!(rows.len(), 21);
        assert_eq!(rows[0]["id"], 1);
        assert_eq!(rows[0]["models"], "model-a");
        assert_eq!(rows[0]["group"], "default");
        assert_eq!(rows[0]["priority"], 3);
        let encoded = serde_json::to_string(&value).unwrap();
        for forbidden in [
            "private-upstream",
            "private-model-name",
            "credential",
            "999001",
            "endpoint",
            "base_url",
            "\"key\"",
        ] {
            assert!(!encoded.contains(forbidden), "{forbidden}");
        }
    }

    #[test]
    fn endpoint_keyword_filters_before_pagination_without_exposing_private_fields() {
        let (mut config, _) = fixture();
        config.upstreams[0].endpoint = "https://selected-provider.invalid/v1"
            .to_owned()
            .try_into()
            .unwrap();
        config.upstreams[20].endpoint = "https://selected-provider.invalid/anthropic"
            .to_owned()
            .try_into()
            .unwrap();
        let value = page(
            &config,
            Params {
                keyword: Some("SELECTED-PROVIDER.INVALID".into()),
                p: Some(2),
                page_size: Some(1),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(value["data"]["total"], 2);
        assert_eq!(value["data"]["items"][0]["id"], 21);
        let encoded = serde_json::to_string(&value).unwrap();
        for private in ["selected-provider", "endpoint", "credential", "base_url"] {
            assert!(!encoded.contains(private), "{private}");
        }
        let empty = page(
            &config,
            Params {
                keyword: Some("unconfigured-provider.invalid".into()),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(empty["data"]["total"], 0);
        assert_eq!(empty["data"]["items"], json!([]));
    }

    #[test]
    fn search_filter_pagination_and_sort_match_configured_values() {
        let (mut config, _) = fixture();
        config.upstreams[20].enabled = false;
        config.upstreams[19].protocol = Protocol::AnthropicMessages;
        let value = page(
            &config,
            Params {
                p: Some(2),
                page_size: Some(10),
                sort_order: Some("desc".into()),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(value["data"]["total"], 21);
        assert_eq!(value["data"]["items"][0]["id"], 11);
        let value = page(
            &config,
            Params {
                group: Some("default".into()),
                model: Some("model-a".into()),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(value["data"]["total"], 1);
        let value = page(
            &config,
            Params {
                status: Some("disabled".into()),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(value["data"]["items"][0]["id"], 21);
        let value = page(
            &config,
            Params {
                channel_type: Some(14),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(value["data"]["items"][0]["id"], 20);
        let value = page(
            &config,
            Params {
                keyword: Some("21".into()),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(value["data"]["total"], 1);
        assert!(
            page(
                &config,
                Params {
                    p: Some(0),
                    ..Params::default()
                }
            )
            .is_err()
        );
        let untagged = page(
            &config,
            Params {
                tag_mode: Some(true),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(untagged["data"]["total"], 0);
        assert_eq!(untagged["data"]["items"], json!([]));
        assert!(
            page(
                &config,
                Params {
                    sort_by: Some("balance".into()),
                    ..Params::default()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn protocol_filter_precedes_summary_and_pagination() {
        let (mut config, _) = fixture();
        config.upstreams[0].protocol = Protocol::AnthropicMessages;
        config.upstreams[1].protocol = Protocol::AnthropicMessages;
        config.upstreams[1].enabled = false;
        let value = page(
            &config,
            Params {
                protocol: Some(Protocol::AnthropicMessages),
                page_size: Some(1),
                p: Some(2),
                statistics: Some(true),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(value["data"]["total"], 2);
        assert_eq!(value["data"]["items"][0]["id"], 2);
        assert_eq!(value["data"]["summary"]["total"], 2);
        assert_eq!(value["data"]["summary"]["enabled"], 1);
        let value = page(
            &config,
            Params {
                protocol: Some(Protocol::AnthropicMessages),
                status: Some("enabled".into()),
                group: Some("default".into()),
                ..Params::default()
            },
        )
        .unwrap();
        assert_eq!(value["data"]["total"], 1);
        assert_eq!(value["data"]["items"][0]["id"], 1);
    }

    pub(super) async fn request(
        app: Router,
        path: &str,
        secret: Option<&str>,
        method: &str,
    ) -> Response {
        let mut request = Request::builder().uri(path).method(method);
        if let Some(secret) = secret {
            request = request.header(header::AUTHORIZATION, format!("Bearer {secret}"));
        }
        app.oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn all_channel_reads_require_authentication_and_prevent_caching() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:1/unused")
            .unwrap();
        let (config, prices) = fixture();
        let app = router(pool, serving(config, prices));
        for path in [
            "/api/channel",
            "/api/channel/",
            "/api/channel/search",
            "/api/channel/ops",
            "/api/channel/1",
        ] {
            let response = request(app.clone(), path, None, "GET").await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        }
    }

    #[sqlx::test(migrations = false)]
    async fn admin_reads_live_snapshot_and_writes_never_claim_success(pool: PgPool) {
        crate::core_schema::init(&pool).await.unwrap();
        let identity = crate::identity::IdentityStore::from_pool(pool.clone());
        let user = identity.bootstrap_user(7, 1).await.unwrap();
        let admin = identity.bootstrap_user(8, 5).await.unwrap();
        let (config, prices) = fixture();
        let serving = serving(config.clone(), prices.clone());
        let app = router(pool, serving.clone());
        let response = request(app.clone(), "/api/channel", Some(&user.secret), "GET").await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        for (path, method, expected) in [
            ("/api/channel", "GET", StatusCode::OK),
            ("/api/channel/search?keyword=21", "GET", StatusCode::OK),
            ("/api/channel/ops", "GET", StatusCode::OK),
            ("/api/channel/1", "GET", StatusCode::OK),
            ("/api/channel/99", "GET", StatusCode::NOT_FOUND),
            ("/api/channel", "POST", StatusCode::NOT_IMPLEMENTED),
            ("/api/channel/", "PUT", StatusCode::NOT_IMPLEMENTED),
            ("/api/channel/1", "DELETE", StatusCode::NOT_IMPLEMENTED),
        ] {
            let response = request(app.clone(), path, Some(&admin.secret), method).await;
            assert_eq!(response.status(), expected, "{method} {path}");
            let value: Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap())
                    .unwrap();
            if path == "/api/channel/ops" {
                assert_eq!(value["data"]["read_only"], true);
                assert_eq!(value["data"]["capabilities"]["update"], false);
            }
        }
        let mut next = config;
        next.version = 2;
        next.upstreams[0].enabled = false;
        let mut prices = prices;
        prices.version = 2;
        serving
            .publish(
                serving.version().unwrap(),
                next,
                Arc::new(PriceSnapshot::compile(prices).unwrap()),
            )
            .unwrap();
        let response = request(app, "/api/channel/1", Some(&admin.secret), "GET").await;
        let value: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap();
        assert_eq!(value["data"]["status"], 2);
    }
}

#[cfg(test)]
#[path = "channel_http/authorization_tests.rs"]
mod authorization_tests;

#[cfg(test)]
#[path = "channel_http/recovery_tests.rs"]
mod recovery_tests;
