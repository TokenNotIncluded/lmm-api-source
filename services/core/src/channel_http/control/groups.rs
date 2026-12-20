//! Manage the routing group directory through versioned Core publications.
use super::*;
use crate::routing::{MAX_MULTIPLIER, ModelGroup, valid_group_name};

#[derive(Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum GroupChange {
    Create { group: String, multiplier_ppm: u32 },
    Rename { group: String, display_name: String },
    SetEnabled { group: String, enabled: bool },
    Delete { group: String },
}
impl GroupChange {
    fn group(&self) -> &str {
        match self {
            Self::Create { group, .. }
            | Self::Rename { group, .. }
            | Self::SetEnabled { group, .. }
            | Self::Delete { group } => group,
        }
    }

    fn apply(
        &self,
        document: &mut ReleaseDocument,
        bindings: &mut Bindings,
    ) -> Result<(), ManagementError> {
        let group = self.group();
        if !valid_group_name(group) {
            return Err(ManagementError::Invalid);
        }
        let position = document.routing.groups.iter().position(|g| g.name == group);
        match self {
            Self::Create { multiplier_ppm, .. } => {
                if group == identity::AUTOMATIC_ROUTING_SELECTION
                    || *multiplier_ppm > MAX_MULTIPLIER
                {
                    return Err(ManagementError::Invalid);
                }
                if position.is_some() || document.pricing.rules.iter().any(|r| r.group == group) {
                    return Err(ManagementError::RoutingGroupExists);
                }
                let prices = bindings.official_prices.get_or_insert_with(|| {
                    official_prices::OfficialPrices::from_existing_multipliers(&document.pricing)
                });
                if !prices.insert_group(group, *multiplier_ppm) {
                    return Err(ManagementError::RoutingGroupExists);
                }
                document.routing.groups.push(ModelGroup {
                    name: group.to_owned(),
                    enabled: true,
                });
            }
            Self::Rename { display_name, .. } => {
                if position.is_none() {
                    return Err(ManagementError::RoutingGroupMissing);
                }
                if !configuration::valid_label(display_name) || display_name.trim() != display_name
                {
                    return Err(ManagementError::Invalid);
                }
                if display_name == group {
                    bindings.group_labels.remove(group);
                } else {
                    bindings
                        .group_labels
                        .insert(group.to_owned(), display_name.clone());
                }
                return Ok(());
            }
            Self::SetEnabled { enabled, .. } => {
                let position = position.ok_or(ManagementError::RoutingGroupMissing)?;
                document.routing.groups[position].enabled = *enabled;
                return Ok(());
            }
            Self::Delete { .. } => {
                let position = position.ok_or(ManagementError::RoutingGroupMissing)?;
                if document.routing.routes.iter().any(|r| r.group == group)
                    || document.routing.aliases.iter().any(|a| a.group == group)
                {
                    return Err(ManagementError::RoutingGroupInUse("routes"));
                }
                if bindings
                    .channel_groups
                    .values()
                    .any(|groups| groups.contains(group))
                {
                    return Err(ManagementError::RoutingGroupInUse("channels"));
                }
                if bindings.assistant_group.as_deref() == Some(group) {
                    return Err(ManagementError::RoutingGroupInUse("assistant"));
                }
                document.routing.groups.remove(position);
                bindings.group_labels.remove(group);
                if let Some(prices) = &mut bindings.official_prices {
                    prices.remove_group(group);
                }
                document.pricing.rules.retain(|rule| rule.group != group);
            }
        }
        // Creating or deleting a group changes its pricing policy. Old prices,
        // drafts and settlements keep their original version and values.
        document.pricing.version = document
            .pricing
            .version
            .checked_add(1)
            .filter(|v| *v <= i64::MAX as u64)
            .ok_or(ManagementError::Invalid)?;
        Ok(())
    }

    async fn validate_references(
        &self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<(), ManagementError> {
        if !matches!(self, Self::Delete { .. }) {
            return Ok(());
        }
        let reference: Option<String> = sqlx::query_scalar(
            "SELECT CASE
                WHEN EXISTS (SELECT 1 FROM core_identity.user_routing_groups
                    WHERE group_name = $1 AND enabled) THEN 'users'
                WHEN EXISTS (SELECT 1 FROM core_identity.api_key_settings k
                    JOIN core_identity.credentials c ON c.id = k.credential_id
                    WHERE ((k.group_name = $1 AND k.group_name <> $2) OR $1 = ANY(k.auto_groups))
                        AND c.revoked_at IS NULL AND c.expires_at > clock_timestamp()) THEN 'keys'
                WHEN EXISTS (SELECT 1 FROM core_request_limits.auto_policy WHERE $1 = ANY(groups))
                    THEN 'auto_order'
                WHEN EXISTS (SELECT 1 FROM core_request_limits.policy WHERE group_limits ? $1)
                    THEN 'limits'
            END",
        )
        .bind(self.group())
        .bind(identity::AUTOMATIC_ROUTING_SELECTION)
        .fetch_one(&mut **tx)
        .await?;
        match reference.as_deref() {
            Some("users") => Err(ManagementError::RoutingGroupInUse("users")),
            Some("keys") => Err(ManagementError::RoutingGroupInUse("keys")),
            Some("auto_order") => Err(ManagementError::RoutingGroupInUse("auto_order")),
            Some("limits") => Err(ManagementError::RoutingGroupInUse("limits")),
            Some(_) => Err(ManagementError::Storage),
            None => Ok(()),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::channel_http) struct GroupInput {
    expected_version: Version,
    change: GroupChange,
    confirmation_digest: Option<String>,
}
impl GroupInput {
    fn prepare(
        &self,
        management: &ManagedChannels,
    ) -> Result<(ReleaseDocument, Bindings, String), ManagementError> {
        let mut document = next_document(management, self.expected_version)?;
        let mut bindings = management.current_bindings()?;
        self.change.apply(&mut document, &mut bindings)?;
        let prepared = serde_json::to_vec(&(
            "lmm-routing-group-change-v1",
            self.expected_version,
            &self.change,
        ))
        .map_err(|_| ManagementError::Invalid)?;
        let digest = crate::hex_codec::encode(Sha256::digest(prepared));
        Ok((document, bindings, digest))
    }
}

pub(in crate::channel_http) async fn preview(
    State(state): State<ChannelState>,
    headers: HeaderMap,
    Json(input): Json<GroupInput>,
) -> Result<Json<Value>, Failure> {
    super::super::admit(&state, &headers).await?;
    let management = state.management.as_ref().ok_or(Failure::Disabled)?;
    let _guard = management.publication.lock().await;
    let (mut tx, _) = management
        .begin(
            bearer(&headers)?,
            Action::ChannelSensitiveWrite,
            super::ReadView::Current,
        )
        .await?;
    let (document, bindings, digest) = input.prepare(management)?;
    input.change.validate_references(&mut tx).await?;
    management.validate_bindings(&document, &bindings, &BTreeSet::new())?;
    tx.rollback().await.map_err(ManagementError::from)?;
    Ok(Json(json!({
        "success": true,
        "data": {
            "saved": false,
            "expected_version": input.expected_version,
            "confirmation_digest": digest,
        },
    })))
}

pub(in crate::channel_http) async fn publish(
    State(state): State<ChannelState>,
    headers: HeaderMap,
    Json(input): Json<GroupInput>,
) -> Result<Json<Value>, Failure> {
    super::super::admit(&state, &headers).await?;
    let management = state.management.as_ref().ok_or(Failure::Disabled)?;
    let _guard = management.publication.lock().await;
    let (mut tx, principal) = management
        .begin(
            bearer(&headers)?,
            Action::ChannelSensitiveWrite,
            super::ReadView::Current,
        )
        .await?;
    let (document, bindings, digest) = input.prepare(management)?;
    if input.confirmation_digest.as_deref() != Some(digest.as_str()) {
        return Err(ManagementError::Invalid.into());
    }
    input.change.validate_references(&mut tx).await?;
    let version = management
        .publish_bindings(
            tx,
            &principal,
            input.expected_version,
            document,
            bindings,
            Vec::new(),
            PublicationChange::Normal {
                action: "channel.group.publish",
                target: json!({"change": input.change, "confirmation_digest": digest}),
            },
        )
        .await?;
    Ok(Json(json!({"success": true, "data": {"version": version}})))
}
