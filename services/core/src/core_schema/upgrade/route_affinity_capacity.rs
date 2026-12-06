//! Exact Core91 -> Core92. Apply the published capacity without losing other data.
use super::*;
pub(super) const PROCEDURE: &str = "core-route-affinity-capacity-v1";
pub(super) const STORE_PREDECESSOR_CATALOG: &str = crate::ssmcp_relay::STORE_CATALOG_SHA256;
pub(in crate::core_schema) const STORE_SUCCESSOR_CATALOG: &str =
    "b3cb9b57f2adb549db8bb3fe1eb16284630cd7d231379ad256f275edafa4709b";
const TARGET: &str = include_str!("route_affinity_capacity_target.json");
const ENGINE: suffix::Suffix = suffix::Suffix {
    hooks: &registry::ROUTE_AFFINITY_CAPACITY,
    procedure: PROCEDURE,
    predecessor_count: 91,
    target_count: 92,
    predecessor_manifest: "cf1ffb1b83ad0d8a51f60b2639c2869f2b91cf9dfa4eee8e5bada9c054e085df",
    predecessor_catalog: "8b6159314bb30e3720ec851fed9b039922f7e2a8767c473c450a105992acea44",
    target_json: TARGET,
    receipt: "core_meta.route_affinity_capacity_upgrades",
};
fn captured() -> Result<(), UpgradeError> {
    let target: serde_json::Value =
        serde_json::from_str(TARGET).map_err(|_| UpgradeError::Storage)?;
    if !target["manifest_sha256"].as_str().is_some_and(digest_hex)
        || !target["catalog_sha256"].as_str().is_some_and(digest_hex)
    {
        return Err(reject("ROUTE_AFFINITY_CAPACITY_TARGET_NOT_CAPTURED"));
    }
    Ok(())
}
pub(super) fn validate(r: &UpgradeRequest) -> Result<(), UpgradeError> {
    captured()?;
    ENGINE.validate(r)
}
pub(super) fn authorize_target() -> Result<(), UpgradeError> {
    captured()?;
    if COMPONENTS.get(91).map(|v| v.0) != Some("route-affinity-capacity") {
        return Err(reject("ROUTE_AFFINITY_CAPACITY_COMPONENT_CHANGED"));
    }
    ENGINE.authorize_target()
}
pub(super) async fn connected(
    c: &mut PgConnection,
    r: &UpgradeRequest,
) -> Result<UpgradeReport, UpgradeError> {
    captured()?;
    ENGINE.connected(c, r).await
}
pub(super) async fn grant_runtime(c: &mut PgConnection, role: &str) -> Result<(), UpgradeError> {
    let cache_writer: bool = sqlx::query_scalar(
        "SELECT has_schema_privilege($1,'core_channels','USAGE')
         AND has_table_privilege($1,'core_channels.affinity_cache','SELECT')
         AND has_table_privilege($1,'core_channels.affinity_cache','INSERT')
         AND has_table_privilege($1,'core_channels.affinity_cache','DELETE')
         AND (SELECT bool_and(has_column_privilege($1,'core_channels.affinity_cache',name,'UPDATE'))
              FROM unnest(ARRAY['rule_name','channel_id','binding_sha256','expires_at','touched_at']) name)",
    )
    .bind(role)
    .fetch_one(&mut *c)
    .await?;
    if cache_writer {
        let sql = format!(
            "GRANT EXECUTE ON FUNCTION public.routing_affinity_capacity(),public.routing_affinity_lock() TO {}",
            quote(role)
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.as_str()))
            .execute(&mut *c)
            .await?;
    }
    Ok(())
}

// Compute the exact surviving rows before installing the publication trigger.
// The receipt retains the complete predecessor digest; every other table and
// sequence remains subject to the suffix engine's ordinary exact comparison.
pub(super) async fn expected_cache(
    c: &mut PgConnection,
    expected: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), UpgradeError> {
    let policy: Option<Option<serde_json::Value>> = sqlx::query_scalar(
        "SELECT c.document->'channel_affinity'
         FROM public.routing_active_release a
         JOIN public.routing_config_versions c ON c.version=a.config_version AND c.sealed
         WHERE a.singleton",
    )
    .fetch_optional(&mut *c)
    .await?;
    let Some(policy) = policy else {
        return Ok(());
    };
    let capacity = match policy {
        None | Some(serde_json::Value::Null) => 0,
        Some(policy) => {
            let enabled = policy["enabled"]
                .as_bool()
                .ok_or_else(|| reject("ROUTE_AFFINITY_CAPACITY_INVALID_POLICY"))?;
            let capacity = policy["max_entries"]
                .as_u64()
                .filter(|n| (1..=1_000_000).contains(n))
                .ok_or_else(|| reject("ROUTE_AFFINITY_CAPACITY_INVALID_POLICY"))?;
            if enabled { capacity } else { 0 }
        }
    };
    let source = format!(
        "SELECT to_jsonb(t) AS row_value FROM
         (SELECT * FROM core_channels.affinity_cache
          ORDER BY touched_at DESC,key_sha256 LIMIT {capacity}) t"
    );
    let digest = request_operations::preservation::row_hash(c, &source).await?;
    expected.insert("core_channels.affinity_cache".into(), digest);
    Ok(())
}
