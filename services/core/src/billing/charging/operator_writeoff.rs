//! Explicit owner waiver of an unresolved model hold. Provider evidence stays intact.
use super::*;
use serde::Deserialize;

pub(crate) const KIND: &str = "operator-model-writeoff:v1";
const MAX_BATCH: usize = 500;
pub(crate) const SPECIAL_KIND: &str = "operator-expired-special-writeoff:v1";
const EXPIRY_GRACE_SECONDS: i64 = 30 * 60;
const AUTO_REASON: &str = "Expired wallet reservation after 30-minute authoritative reconciliation grace; zero-debit waiver";
const ASSISTANT_FAILURE_NOTICE: &str = "[System notice] This request timed out without a verified settlement. All reserved credits have been returned; no charge was made. Please retry if needed.";

/// Private input for the offline model write-off command.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperatorWriteoffRequest {
    pub request_ids: Vec<String>,
    pub reason: String,
    pub confirmation_digest: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) request_id: String,
    pub(crate) model: String,
    pub(crate) group: String,
    pub(crate) payer_account_id: i64,
    pub(crate) revision: i64,
    pub(crate) release_credits: i64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Audit {
    pub(crate) kind: String,
    operator: String,
    reason: String,
    confirmation_digest: String,
    pub(crate) entry: Entry,
}

impl Charging {
    /// Trusted host recovery, after the ordinary terminal-evidence pass. Never
    /// expose a caller-selected deadline or waiver through model HTTP or RPC.
    pub(crate) async fn waive_expired_wallet_holds(&self, limit: i64) -> Result<usize> {
        self.reproject_audited_special_waivers(limit).await?;
        self.waive_expired_wallet_holds_with_grace(limit, EXPIRY_GRACE_SECONDS)
            .await
    }

    // The prior owner incident repair wrote immutable zero-capture receipts
    // before this Core version could consume their audit. Repair only those
    // derived rows, and only after validating the terminal and hold binding.
    async fn reproject_audited_special_waivers(&self, limit: i64) -> Result<()> {
        if !(1..=500).contains(&limit) {
            return Err(Error::Invalid);
        }
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT d.request_id FROM core_channels.projection_dirty d
             JOIN core_charging.usage_events e ON e.request_id=d.request_id AND e.event_id=$1
             ORDER BY d.request_id LIMIT $2",
        )
        .bind(SPECIAL_KIND)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        for id in ids {
            let mut tx = self.begin().await?;
            lock(&mut tx, &id).await?;
            let charge = load(&mut tx, &id).await?.charge;
            let audit: Value = sqlx::query_scalar(
                "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id=$2",
            )
            .bind(&id)
            .bind(SPECIAL_KIND)
            .fetch_one(&mut *tx)
            .await?;
            if charge.state != "settled"
                || charge.outcome.as_deref() != Some("failed")
                || charge.settled != 0
                || charge.refunded != 0
                || charge.source != Source::Wallet
                || charge.usage != Usage::default()
                || audit["kind"] != SPECIAL_KIND
                || audit["entry"]["request_id"].as_str() != Some(id.as_str())
                || audit["entry"]["revision"]
                    .as_i64()
                    .and_then(|n| n.checked_add(1))
                    != Some(charge.revision)
                || audit["entry"]["held"].as_i64()
                    != Some(writeoff_hold(&mut tx, &charge, true).await?)
            {
                return Err(Error::Conflict);
            }
            record_channel_charge(&mut tx, &charge).await?;
            commit(tx).await?;
        }
        Ok(())
    }

    pub(in crate::billing::charging) async fn waive_expired_wallet_holds_with_grace(
        &self,
        limit: i64,
        grace: i64,
    ) -> Result<usize> {
        if !(1..=500).contains(&limit) || grace < 0 {
            return Err(Error::Invalid);
        }
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT r.id FROM core_charging.requests r
             WHERE r.state='reconcile' AND r.hard_deadline <= floor(extract(epoch FROM clock_timestamp()))::bigint-$1
               AND r.source_subscription_id IS NULL AND r.input_tokens=0 AND r.cached_tokens=0
               AND r.output_tokens=0 AND r.image_usage IS NULL AND r.settled=0 AND r.refunded=0
               AND NOT (r.price ?| ARRAY['audio','tool','text_request','grounding'])
               AND EXISTS(SELECT 1 FROM core_charging.ledger_holds h WHERE h.request_id=r.id AND NOT h.closed)
               AND NOT EXISTS(SELECT 1 FROM core_assistant.agent_rounds a WHERE a.model_request_id=r.id)
               AND (r.image_operation_id IS NULL OR EXISTS(SELECT 1 FROM core_image.operations i
                 WHERE i.id=r.image_operation_id AND i.state='dispatching' AND i.charge_id=r.id AND i.output IS NULL AND i.image_usage IS NULL))
               AND (r.assistant_grant_id IS NULL OR EXISTS(SELECT 1 FROM core_assistant.operations o
                 WHERE o.request_id=r.id AND o.grant_id=r.assistant_grant_id AND o.answer_text IS NULL AND o.gift_receipt IS NULL))
             ORDER BY r.hard_deadline,r.id LIMIT $2",
        ).bind(grace).bind(limit).fetch_all(&self.pool).await?;
        let mut count = 0;
        for id in ids {
            let mut tx = self.begin().await?;
            lock(&mut tx, &id).await?;
            let charge = load(&mut tx, &id).await?.charge;
            if charge.state != "reconcile"
                || charge.hard_deadline > now(&mut tx).await?.saturating_sub(grace)
                || charge.source != Source::Wallet
                || charge.usage != Usage::default()
                || charge.settled != 0
                || charge.refunded != 0
                || charge.price.audio.is_some()
                || charge.price.tool.is_some()
                || charge.price.text_request.is_some()
                || charge.price.grounding.is_some()
            {
                continue;
            }
            let held = writeoff_hold(&mut tx, &charge, false).await?;
            let actor: String = sqlx::query_scalar("SELECT session_user::text")
                .fetch_one(&mut *tx)
                .await?;
            let kind = if charge.price.image.is_some() {
                Some("image")
            } else if charge.oauth_source.is_some() {
                Some("oauth")
            } else if charge.key_id.is_none() {
                Some("assistant")
            } else {
                None
            };
            let evidence = if let Some(kind) = kind {
                if kind == "assistant" {
                    // A legacy assistant operation requires an explicit system
                    // notice in the same transaction, not fabricated upstream output.
                    let changed=sqlx::query("UPDATE core_assistant.operations o SET answer_text=$2,completed_at=floor(extract(epoch FROM clock_timestamp()))::bigint
                       FROM core_charging.requests r WHERE r.id=$1 AND o.request_id=r.id AND o.grant_id=r.assistant_grant_id
                       AND o.answer_text IS NULL AND o.gift_receipt IS NULL
                       AND NOT EXISTS(SELECT 1 FROM core_assistant.agent_rounds a WHERE a.model_request_id=r.id)")
                        .bind(&id).bind(ASSISTANT_FAILURE_NOTICE).execute(&mut *tx).await?.rows_affected();
                    if changed != 1 {
                        continue;
                    }
                }
                event(
                    &mut tx,
                    &id,
                    SPECIAL_KIND,
                    json!({
                        "kind":SPECIAL_KIND,"operator":actor,"reason":AUTO_REASON,
                        "entry":{"request_id":id,"revision":charge.revision,"held":held,"kind":kind}
                    }),
                )
                .await?;
                SPECIAL_KIND
            } else {
                let entry = prepare(&mut tx, &charge).await?;
                let confirmation_digest =
                    crate::hex_codec::encode(hash(&(KIND, &actor, AUTO_REASON, &entry))?);
                event(
                    &mut tx,
                    &id,
                    KIND,
                    json(&Audit {
                        kind: KIND.into(),
                        operator: actor,
                        reason: AUTO_REASON.into(),
                        confirmation_digest,
                        entry,
                    })?,
                )
                .await?;
                KIND
            };
            self.post_settlement(
                &mut tx,
                charge,
                Usage::default(),
                Outcome::Failed,
                Some(evidence),
                0,
            )
            .await?;
            commit(tx).await?;
            count += 1;
        }
        Ok(count)
    }

    /// Preview or release the listed unknown wallet holds as the database owner.
    ///
    /// # Errors
    ///
    /// Rejects non-owner connections, changed confirmations and requests outside
    /// unresolved native text wallet charging.
    pub async fn operator_writeoff(&self, mut request: OperatorWriteoffRequest) -> Result<Value> {
        if !(1..=MAX_BATCH).contains(&request.request_ids.len())
            || request.request_ids.iter().any(|id| {
                id.len() != 64
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
            || request.reason.trim().is_empty()
            || request.reason.len() > 512
            || request.reason.chars().any(char::is_control)
        {
            return Err(Error::Invalid);
        }
        request.request_ids.sort_unstable();
        if request
            .request_ids
            .windows(2)
            .any(|pair| pair[0] == pair[1])
        {
            return Err(Error::Invalid);
        }

        let mut tx = self.begin().await?;
        let applying = request.confirmation_digest.is_some();
        if !applying {
            sqlx::query("SET TRANSACTION READ ONLY")
                .execute(&mut *tx)
                .await?;
        }
        let (database, operator, owner): (String, String, bool) = sqlx::query_as(
            "SELECT pg_catalog.current_database()::text, session_user::text, \
             (current_user=session_user OR EXISTS(SELECT FROM pg_catalog.pg_roles \
                 WHERE rolname=current_user AND NOT rolcanlogin)) \
             AND (SELECT pg_catalog.pg_get_userbyid(datdba)=current_user \
                  FROM pg_catalog.pg_database WHERE datname=pg_catalog.current_database()) \
             AND (SELECT pg_catalog.count(*)=4 \
                  AND pg_catalog.bool_and(pg_catalog.pg_get_userbyid(relowner)=current_user) \
                  FROM pg_catalog.pg_class WHERE oid IN ( \
                     pg_catalog.to_regclass('core_charging.requests'), \
                     pg_catalog.to_regclass('core_charging.usage_events'), \
                     pg_catalog.to_regclass('core_charging.ledger_commands'), \
                     pg_catalog.to_regclass('core_charging.ledger_holds')))",
        )
        .fetch_one(&mut *tx)
        .await?;
        if !owner {
            return Err(Error::Forbidden);
        }

        let mut entries = Vec::with_capacity(request.request_ids.len());
        let mut pending = Vec::with_capacity(request.request_ids.len());
        for id in &request.request_ids {
            if applying {
                lock(&mut tx, id).await?;
            }
            let charge = select_stored(&mut tx, id, applying)
                .await?
                .ok_or(Error::NotFound)?
                .charge;
            if let Some(digest) = &request.confirmation_digest
                && charge.state == "settled"
                && charge.outcome.as_deref() == Some("failed")
                && charge.settled == 0
            {
                entries.push(replayed(&mut tx, &charge, digest, &request.reason).await?);
                continue;
            }
            entries.push(prepare(&mut tx, &charge).await?);
            pending.push(charge);
        }

        let digest = crate::hex_codec::encode(hash(&(
            KIND,
            &database,
            &operator,
            &request.reason,
            &entries,
        ))?);
        let total = entries.iter().try_fold(0_i64, |sum, entry| {
            sum.checked_add(entry.release_credits).ok_or(Error::Invalid)
        })?;
        let receipt = json!({
            "mode": if applying { "applied" } else { "preview" },
            "kind": KIND,
            "operator": operator,
            "confirmation_digest": digest,
            "reason": request.reason,
            "charge_credits": 0,
            "release_credits": total,
            "entries": entries,
        });
        let Some(confirmed) = &request.confirmation_digest else {
            tx.rollback().await?;
            return Ok(receipt);
        };
        if confirmed != &digest || (!pending.is_empty() && pending.len() != entries.len()) {
            return Err(Error::Conflict);
        }
        for (charge, entry) in pending.iter().zip(entries) {
            event(
                &mut tx,
                &charge.id,
                KIND,
                json(&Audit {
                    kind: KIND.into(),
                    operator: operator.clone(),
                    reason: request.reason.clone(),
                    confirmation_digest: digest.clone(),
                    entry,
                })?,
            )
            .await?;
            self.post_settlement(
                &mut tx,
                charge.clone(),
                Usage::default(),
                Outcome::Failed,
                Some(KIND),
                0,
            )
            .await?;
        }
        commit(tx).await?;
        Ok(receipt)
    }
}

async fn prepare(c: &mut PgConnection, charge: &Charge) -> Result<Entry> {
    if charge.state != "reconcile"
        || charge.source != Source::Wallet
        || charge.key_id.is_none()
        || charge.oauth_source.is_some()
        || charge.price.image.is_some()
        || charge.price.audio.is_some()
        || charge.price.tool.is_some()
        || charge.price.text_request.is_some()
        || charge.price.grounding.is_some()
        || charge.usage != Usage::default()
        || charge.settled != 0
        || charge.refunded != 0
        || charge.reserved <= 0
    {
        return Err(Error::WrongState);
    }
    Ok(Entry {
        request_id: charge.id.clone(),
        model: charge.price.model.clone(),
        group: charge.price.group.clone(),
        payer_account_id: charge.payer_account_id,
        revision: charge.revision,
        release_credits: writeoff_hold(c, charge, false).await?,
    })
}

async fn writeoff_hold(c: &mut PgConnection, charge: &Charge, closed: bool) -> Result<i64> {
    let (held, intact, scaled): (i64, bool, bool) = sqlx::query_as(
        "SELECT COALESCE(sum(reserved),0)::bigint,
         COALESCE(bool_and(closed=$2 AND captured=0 AND refunded=0),false),
         EXISTS(SELECT 1 FROM core_charging.usage_events WHERE request_id=$1 AND event_id=$3)
         FROM core_charging.ledger_holds WHERE request_id=$1",
    )
    .bind(&charge.id)
    .bind(closed)
    .bind(WALLET_INITIAL_HOLD_EVENT)
    .fetch_one(c)
    .await?;
    if !intact || held <= 0 || held > charge.reserved || (!scaled && held != charge.reserved) {
        return Err(Error::Conflict);
    }
    Ok(held)
}

async fn replayed(
    c: &mut PgConnection,
    charge: &Charge,
    digest: &str,
    reason: &str,
) -> Result<Entry> {
    let event: Value = sqlx::query_scalar(
        "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id=$2",
    )
    .bind(&charge.id)
    .bind(KIND)
    .fetch_optional(&mut *c)
    .await?
    .ok_or(Error::Conflict)?;
    let audit: Audit = serde_json::from_value(event).map_err(|_| Error::Conflict)?;
    let entry = audit.entry;
    if audit.kind != KIND
        || audit.confirmation_digest != digest
        || audit.reason != reason
        || entry.request_id != charge.id
        || entry.payer_account_id != charge.payer_account_id
        || entry.release_credits != writeoff_hold(c, charge, true).await?
        || entry.revision.checked_add(1) != Some(charge.revision)
    {
        return Err(Error::Conflict);
    }
    Ok(entry)
}
