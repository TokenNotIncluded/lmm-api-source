//! Stable model-request core. No extension runtime or Go dependency belongs here.
//!
//! PostgreSQL identity is usable in isolation. Public paid model endpoints stay
//! disabled until durable billing and routing adapters are integrated.
pub mod abuse;
pub mod accounts;
pub mod assistant_model;
pub mod assistant_tools_core;
pub mod billing;
pub mod bounties;
pub mod builtins;
pub mod channel_http;
pub mod checkins;
#[cfg(test)]
pub mod checkins_http;
pub mod commerce;
pub mod community_read;
pub mod config;
pub mod console_compat;
pub mod core_schema;
mod crypto_key_material;
pub mod directory_ads;
pub mod edge_access;
pub mod events;
pub mod finance_export;
pub mod financial_profile;
pub mod funding;
pub mod gift;
mod go_json;
pub mod hero_sms;
mod hex_codec;
pub mod history_http;
pub mod history_read;
mod html;
pub mod http;
mod http_client;
pub mod identity;
pub mod identity_http;
pub mod image;
#[cfg(unix)]
pub mod internal_rpc;
// Protobuf data and service traits are OS-neutral. The private listener is
// deliberately unavailable without Unix socket authorization.
#[cfg(not(unix))]
#[path = "internal_rpc_portable.rs"]
pub mod internal_rpc;
pub mod legacy_auth;
pub mod lifecycle;
pub mod log_redact;
pub mod market_oauth;
pub mod model_http;
pub mod native_key_read;
pub mod network_access;
pub mod oauth2_balance;
pub mod oauth2_http;
pub mod operations;
pub mod options_http;
pub mod payments;
pub mod pricing_http;
pub mod promotions;
pub mod public_server;
pub mod relay;
pub mod request_limits;
pub mod routing;
pub mod runtime_database;
pub mod ssmcp_relay;
pub mod subscriptions;
pub mod support_projection;
pub mod system_info;
#[cfg(test)]
#[path = "../tests/common/runtime.rs"]
pub(crate) mod test_runtime;
pub mod tool_market;
pub mod topup_info_http;
pub mod upgrade_history;
#[cfg(unix)]
pub mod upgrade_offline;
pub mod upstream_cost;
pub mod usage;
pub mod wallet;
pub mod wallet_history_read_http;
pub mod wallet_topup_snapshot;

pub mod humangrant;

#[cfg(test)]
mod independent_966_log_tests;

pub mod email_delivery;
pub mod email_http;

pub mod affiliate;

pub mod checkin_challenge;
pub mod checkin_ledger;

#[cfg(test)]
extern crate self as lmm_core;

#[cfg(all(test, unix))]
#[path = "../tests/common/pg_commit_fault.rs"]
pub(crate) mod test_pg_commit_fault;
