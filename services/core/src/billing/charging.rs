//! Transactional charging for a fresh PostgreSQL core. No HTTP/Go write API.
//! The host must supply task 02's transactional ledger adapter before forwarding.
mod authority;
pub(crate) mod contract;
mod engine;
pub(crate) mod legacy_precharge;
mod limits;
mod types;

pub(crate) use engine::WALLET_INITIAL_HOLD_EVENT;
pub(crate) use engine::operator_reconcile::{
    EVENT as OPERATOR_RECONCILE_EVENT, corrected_observation,
};
pub(crate) use engine::operator_writeoff::{
    Audit as WriteoffAudit, KIND as OPERATOR_WRITEOFF_EVENT,
};
pub use engine::{
    Charging, operator_reconcile::OperatorReconcileRequest,
    operator_writeoff::OperatorWriteoffRequest,
};
pub(crate) use limits::key_quota_breakdown;
pub use limits::{external_budgets, key_quota_snapshot, key_quota_snapshot_for_issuer};
pub use types::*;

pub const SCHEMA: &str = include_str!("../../schema/charging.sql");

#[cfg(test)]
mod tests;
