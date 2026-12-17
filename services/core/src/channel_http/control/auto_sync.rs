//! Scheduled discovery never edits prices, routes or the operator's pending list.
use super::*;
use sqlx::Connection as _;

pub(in crate::channel_http) async fn configure(
    State(state): State<ChannelState>,
    headers: HeaderMap,
    Path(id): Path<u64>,
    Json(input): Json<StatusInput>,
) -> Result<Json<Value>, Failure> {
    super::super::admit(&state, &headers).await?;
    let manager = state.management.as_ref().ok_or(Failure::Disabled)?;
    manager.synchronize_if_changed().await?;
    let _guard = manager.publication.lock().await;
    let (mut tx, principal) = manager
        .begin(
            bearer(&headers)?,
            Action::ChannelSensitiveWrite,
            ReadView::Current,
        )
        .await?;
    // This permission also gates the manual non-generating catalogue probe.
    authorize_action(&mut tx, &principal, Action::ChannelOperate).await?;
    let document = next_document(manager, input.expected_version)?;
    if !document.routing.upstreams.iter().any(|u| u.id == id) {
        return Err(Failure::NotFound);
    }
    let mut bindings = manager.current_bindings()?;
    if input.enabled {
        bindings.catalog_auto_sync.insert(id, principal.user_id);
    } else {
        bindings.catalog_auto_sync.remove(&id);
    }
    let version = manager
        .publish_bindings(
            tx,
            &principal,
            input.expected_version,
            document,
            bindings,
            vec![],
            PublicationChange::Normal {
                action: "channel.models.auto_sync.configure",
                target: json!({"id": id, "enabled": input.enabled}),
            },
        )
        .await?;
    Ok(Json(
        json!({"success":true, "data":{"version":version, "enabled":input.enabled}}),
    ))
}

impl ManagedChannels {
    pub(crate) async fn run_catalog_sync(&self, mut stop: tokio::sync::watch::Receiver<bool>) {
        loop {
            tokio::select! {
                _ = stop.changed() => return,
                _ = tokio::time::sleep(std::time::Duration::from_secs(30)) => {}
            }
            if *stop.borrow() {
                return;
            }
            tokio::select! {
                _ = stop.changed() => return,
                result = self.sync_due_catalog() => if result.is_err() {
                    eprintln!("channel catalog sync deferred");
                }
            }
        }
    }

    // Read at most one provider per tick. The database clock and lease are
    // shared by both nodes. Avoid occupying a billing pool slot during HTTP.
    pub(in crate::channel_http) async fn sync_due_catalog(&self) -> Result<(), Failure> {
        let (version, enabled) = {
            let bindings = self.bindings.read().map_err(|_| ManagementError::Storage)?;
            (bindings.0, bindings.1.catalog_auto_sync.clone())
        };
        if enabled.is_empty() {
            return Ok(());
        }
        let document = self
            .routing
            .catalog_document()
            .map_err(|_| ManagementError::Storage)?;
        if version != document.routing.version {
            return Err(ManagementError::Conflict.into());
        }
        let ids: Vec<i64> = document
            .routing
            .upstreams
            .iter()
            .filter(|u| u.enabled && enabled.contains_key(&u.id))
            .map(|u| u.id as i64)
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        let actors: Vec<_> = ids.iter().map(|id| enabled[&(*id as u64)]).collect();
        let due = sqlx::query_scalar::<_, i64>(
            "SELECT c.id FROM unnest($1::bigint[], $2::bigint[]) AS c(id,actor)
             JOIN core_identity.users u ON u.id=c.actor AND u.active AND u.platform_role IN ('admin','superadmin')
             LEFT JOIN core_channels.catalog_observations o ON o.channel_id=c.id
             WHERE o.observed_at IS NULL OR o.observed_at <= clock_timestamp() - interval '1 hour'
             ORDER BY o.observed_at NULLS FIRST, c.id LIMIT 1",
        )
        .bind(&ids).bind(&actors)
        .fetch_optional(&self.pool)
        .await
        .map_err(ManagementError::from)?;
        let Some(id) = due else {
            return Ok(());
        };
        let gateway = self.gateway.as_ref().ok_or(Failure::Disabled)?;
        let upstream = document
            .routing
            .upstreams
            .iter()
            .find(|u| u.id == id as u64)
            .ok_or(Failure::NotFound)?;
        let actor = *enabled.get(&upstream.id).ok_or(Failure::Disabled)?;
        let expected = Version::of(&document);
        // Dedicated session. Closing it also releases the lock on cancellation.
        let mut lease = sqlx::PgConnection::connect_with(self.pool.connect_options().as_ref())
            .await
            .map_err(ManagementError::from)?;
        sqlx::query("SET statement_timeout='5s'")
            .execute(&mut lease)
            .await
            .map_err(ManagementError::from)?;
        let won: bool = sqlx::query_scalar(
            "SELECT pg_try_advisory_lock(hashtextextended('lmm:catalog-sync',0))",
        )
        .fetch_one(&mut lease)
        .await
        .map_err(ManagementError::from)?;
        if !won {
            return Ok(());
        }
        let start: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
            "SELECT clock_timestamp() WHERE EXISTS (
              SELECT 1 FROM core_identity.users WHERE id=$3 AND active AND platform_role IN ('admin','superadmin')
             ) AND
             (public.routing_control_read() #>> '{routing,version}')::bigint=$1
             AND NOT EXISTS(SELECT 1 FROM core_channels.catalog_observations
              WHERE channel_id=$2 AND observed_at > clock_timestamp() - interval '1 hour')"
        ).bind(version as i64).bind(id).bind(actor).fetch_optional(&mut lease).await.map_err(ManagementError::from)?;
        let Some(start) = start else {
            return Ok(());
        };
        let timer = std::time::Instant::now();
        let result = gateway.probe_channel_snapshot(upstream, None).await;
        let elapsed = timer.elapsed().as_millis().min(9_007_199_254_740_991) as i64;
        let _guard = self.publication.lock().await;
        let mut tx = lease.begin().await.map_err(ManagementError::from)?;
        sqlx::query("SET LOCAL lock_timeout='500ms'")
            .execute(&mut *tx)
            .await
            .map_err(ManagementError::from)?;
        sqlx::query("SET LOCAL statement_timeout='5s'")
            .execute(&mut *tx)
            .await
            .map_err(ManagementError::from)?;
        sqlx::query("SELECT public.routing_control_balance_lock()")
            .execute(&mut *tx)
            .await
            .map_err(ManagementError::from)?;
        let (active, mut bindings) = observations::snapshot(&mut tx, self).await?;
        if Version::of(&active) != expected
            || bindings.catalog_auto_sync.get(&upstream.id) != Some(&actor)
            || !active.routing.upstreams.iter().any(|u| u == upstream)
        {
            return Err(ManagementError::Conflict.into());
        }
        accounting::usable(&mut tx, upstream.id).await?;
        let models = result
            .ok()
            .map(|probe| probe.models)
            .filter(|models| !models.is_empty() && models.iter().all(|m| !m.trim().is_empty()));
        observations::record(&mut tx, upstream, start, models.is_some(), elapsed).await?;
        if let Some(models) = models.as_ref()
            && bindings
                .discoveries
                .get(&upstream.id)
                .is_none_or(|old| old.models != *models)
        {
            let pending_models = bindings
                .discoveries
                .remove(&upstream.id)
                .map(|old| old.pending_models)
                .unwrap_or_default();
            bindings.discoveries.insert(
                upstream.id,
                catalog::Discovery {
                    models: models.clone(),
                    observed_at: start.timestamp(),
                    pending_models,
                },
            );
            let next = next_document(self, expected)?;
            self.commit_publication(
                tx,
                (actor, None),
                expected,
                next,
                bindings,
                vec![],
                PublicationChange::Normal {
                    action: "channel.models.auto_sync",
                    target: json!({"id":id,"model_count":models.len(),"scheduled":true}),
                },
            )
            .await?;
        } else {
            // A failure, empty result or unchanged set must not churn releases.
            sqlx::query(
                "INSERT INTO core_identity.audit(actor_user_id,credential_id,action,target)
                         VALUES($1,NULL,'channel.models.auto_sync.observe',$2)",
            )
            .bind(actor)
            .bind(json!({"id":id,"scheduled":true,"success":models.is_some()}))
            .execute(&mut *tx)
            .await
            .map_err(ManagementError::from)?;
            tx.commit()
                .await
                .map_err(|_| ManagementError::CommitUnknown)?;
        }
        Ok(())
    }
}
