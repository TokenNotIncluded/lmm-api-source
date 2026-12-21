//! Exact Core93 -> Core94, including the four supported optional relay catalogs.
use super::*;
#[cfg(all(test, unix))]
mod capture;
pub(super) const PROCEDURE: &str = "core-git-store-sales-credit-v1";
const TARGET: &str = include_str!("git_store_sales_credit_target.json");
const OPTIONAL_TARGETS: &str = include_str!("git_store_sales_credit_optional_targets.json");
const PREDECESSOR: &str = "9fd87356a436b42b0c04840d2be468c1d4b6db3a176bc0ce65c432b9b91f97e7";
const OPTIONAL_PREDECESSORS: [&str; 4] = [
    "33ea280a0eb5153d0f32a076465854977f9deef5d4c8c0669e1e58fbefcc19bc",
    "1f9f13ecf3e68fc3a73b55f8265c056552bafb303b0b5df9e1f4fe66471f8637",
    "87e864e8b6e6696ff0f39966ca723c785c3f2cc0be287dace28d034f545f6f1c",
    "4de1c4373f9c54e1d0d8d86c37e40a537b89892877c2057903665d184337df91",
];
const ENGINE: suffix::Suffix = suffix::Suffix {
    hooks: &registry::GIT_STORE_SALES_CREDIT,
    procedure: PROCEDURE,
    predecessor_count: 93,
    target_count: 94,
    predecessor_manifest: "6b28c1ef48fb1feb359f297ac2c0bc3573cd56627c5579e55a1175fb4331d84d",
    predecessor_catalog: PREDECESSOR,
    target_json: TARGET,
    receipt: "core_meta.git_store_sales_credit_upgrades",
};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionalTarget {
    predecessor_catalog_sha256: String,
    catalog_sha256: Option<String>,
}
fn optional_targets() -> Result<Vec<OptionalTarget>, UpgradeError> {
    let values: Vec<OptionalTarget> =
        serde_json::from_str(OPTIONAL_TARGETS).map_err(|_| UpgradeError::Storage)?;
    if values.len() != OPTIONAL_PREDECESSORS.len()
        || values
            .iter()
            .zip(OPTIONAL_PREDECESSORS)
            .any(|(value, prior)| {
                value.predecessor_catalog_sha256 != prior
                    || !value.catalog_sha256.as_deref().is_some_and(digest_hex)
            })
    {
        return Err(reject(
            "GIT_STORE_SALES_CREDIT_OPTIONAL_TARGETS_NOT_CAPTURED",
        ));
    }
    Ok(values)
}
pub(super) fn predecessor_literal(value: &str) -> Option<&'static str> {
    [PREDECESSOR]
        .into_iter()
        .chain(OPTIONAL_PREDECESSORS)
        .find(|expected| *expected == value)
}
pub(super) fn optional_successor(value: &str) -> Result<Option<String>, UpgradeError> {
    Ok(optional_targets()?
        .into_iter()
        .find(|entry| entry.predecessor_catalog_sha256 == value)
        .and_then(|entry| entry.catalog_sha256))
}
pub(in crate::core_schema) fn is_optional_successor(value: &str) -> bool {
    optional_targets().is_ok_and(|entries| {
        entries
            .iter()
            .any(|entry| entry.catalog_sha256.as_deref() == Some(value))
    })
}
fn captured() -> Result<(), UpgradeError> {
    let target: serde_json::Value =
        serde_json::from_str(TARGET).map_err(|_| UpgradeError::Storage)?;
    if !target["manifest_sha256"].as_str().is_some_and(digest_hex)
        || !target["catalog_sha256"].as_str().is_some_and(digest_hex)
    {
        return Err(reject("GIT_STORE_SALES_CREDIT_TARGET_NOT_CAPTURED"));
    }
    optional_targets()?;
    Ok(())
}
pub(super) fn validate(request: &UpgradeRequest) -> Result<(), UpgradeError> {
    captured()?;
    ENGINE.validate(request)
}
pub(super) fn authorize_target() -> Result<(), UpgradeError> {
    captured()?;
    if COMPONENTS.get(93).map(|component| component.0) != Some("git-store-sales-credit") {
        return Err(reject("GIT_STORE_SALES_CREDIT_COMPONENT_CHANGED"));
    }
    ENGINE.authorize_target()
}
pub(super) async fn connected(
    connection: &mut PgConnection,
    request: &UpgradeRequest,
) -> Result<UpgradeReport, UpgradeError> {
    captured()?;
    ENGINE.connected(connection, request).await
}
// Existing open/post function signatures retain their owner and ACLs.
// Sales buckets grant no new runtime table-write capability.
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_pins_are_finite_and_old_optional_catalogs_never_authorize_core94() {
        for old in [PREDECESSOR].into_iter().chain(OPTIONAL_PREDECESSORS) {
            assert!(!is_optional_successor(old));
        }
        assert!(!is_optional_successor(&"ff".repeat(32)));
        let target: serde_json::Value = serde_json::from_str(TARGET).unwrap();
        if target["manifest_sha256"].is_null() || target["catalog_sha256"].is_null() {
            assert!(matches!(
                authorize_target(),
                Err(UpgradeError::Rejected(
                    "GIT_STORE_SALES_CREDIT_TARGET_NOT_CAPTURED"
                ))
            ));
        }
    }
}
