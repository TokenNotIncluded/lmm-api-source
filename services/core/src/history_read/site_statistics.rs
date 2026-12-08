//! Exact all-site audit projection; never imports, settles or prices money.
use super::{HistoryError, HistoryStore, ReadRoute, authorize};
use serde::Serialize;
use sqlx::Row;

/// Public order counts use the Web contract's exact JSON integer range.
const MAX_JSON_SAFE_COUNT: i64 = 9_007_199_254_740_991;

#[derive(Debug, Serialize)]
pub struct SiteStatistics {
    pub as_of: i64,
    pub credits_per_usd: i64,
    pub total_used_credits: String,
    pub total_balance_credits: String,
    pub recharge: RechargeStatistics,
}

#[derive(Debug, Serialize)]
pub struct RechargeStatistics {
    pub currencies: Vec<RechargeCurrency>,
    pub virtual_units: Vec<RechargeCurrency>,
    pub confirmed_orders: i64,
    pub unconfirmed_orders: i64,
    pub invalid_orders: i64,
}

#[derive(Debug, Serialize)]
pub struct VerifiedSiteStatistics {
    pub as_of: i64,
    pub credits_per_usd: i64,
    pub total_used_credits: Option<String>,
    /// Usable only as a subtotal when some verified openings lack usage counters.
    pub verified_used_credits: Option<String>,
    pub total_balance_credits: Option<String>,
    pub recharge: Option<RechargeStatistics>,
    pub order_exceptions: Option<OrderExceptions>,
    pub credit_coverage: CreditCoverage,
}

#[derive(Debug, Serialize)]
pub struct CreditCoverage {
    pub unverified_origins: i64,
    pub missing_usage_baselines: i64,
    pub incomplete_wallets: i64,
    pub invalid_settlements: i64,
}

#[derive(Debug, Serialize)]
pub struct OrderExceptions {
    pub unconfirmed_orders: i64,
    pub invalid_orders: i64,
}

#[derive(Debug, Serialize)]
pub struct RechargeCurrency {
    pub currency: String,
    pub gross_amount_micros: String,
    pub refunded_amount_micros: String,
    pub net_amount_micros: String,
    pub orders: i64,
}

fn sql_failure(stage: &'static str) -> impl FnOnce(sqlx::Error) -> HistoryError {
    move |error| {
        let state = error.as_database_error().and_then(|db| db.code());
        let kind = match &error {
            sqlx::Error::Database(_) => "database",
            sqlx::Error::PoolTimedOut => "pool_timeout",
            sqlx::Error::PoolClosed => "pool_closed",
            _ => "client",
        };
        eprintln!(
            "site_statistics_unavailable reason=sql stage={stage} kind={kind} sqlstate={}",
            state
                .as_deref()
                .filter(|code| code.len() == 5
                    && code
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
                .unwrap_or("none")
        );
        HistoryError::Unavailable
    }
}

fn coverage_ok(available: bool, reason: &'static str) -> bool {
    if !available {
        eprintln!("site_statistics_unavailable reason={reason}");
    }
    available
}

impl HistoryStore {
    pub async fn site_statistics(&self, secret: &str) -> Result<SiteStatistics, HistoryError> {
        let sections = self.verified_site_statistics(secret).await?;
        Ok(SiteStatistics {
            as_of: sections.as_of,
            credits_per_usd: sections.credits_per_usd,
            total_used_credits: sections
                .total_used_credits
                .ok_or(HistoryError::Unavailable)?,
            total_balance_credits: sections
                .total_balance_credits
                .ok_or(HistoryError::Unavailable)?,
            recharge: sections.recharge.ok_or(HistoryError::Unavailable)?,
        })
    }

    pub async fn verified_site_statistics(
        &self,
        secret: &str,
    ) -> Result<VerifiedSiteStatistics, HistoryError> {
        let mut tx = self.read_snapshot().await.inspect_err(|_| {
            eprintln!("site_statistics_unavailable reason=snapshot");
        })?;
        authorize(&mut tx, secret, ReadRoute::Administrator)
            .await
            .inspect_err(|error| {
                if matches!(error, HistoryError::Unavailable) {
                    eprintln!("site_statistics_unavailable reason=authorization_store");
                }
            })?;

        // A source is complete only with all its rows and the very same opening
        // lineage. Neither the global flag nor somebody else's history proves a
        // missing user's normalized consumption or original payment amounts.
        let invalid_sources: bool = sqlx::query_scalar(
            r#"SELECT EXISTS (
 SELECT 1 FROM core_history.finance_sources s WHERE NOT s.complete
 OR s.contract<>'core.site-finance-source.v1' OR s.credits_per_usd<>500000
 OR s.user_count<>(SELECT count(*) FROM core_history.finance_users u WHERE u.source_key=s.source_key)
) OR EXISTS (
 SELECT 1 FROM core_history.finance_users f
 JOIN core_history.finance_sources s USING(source_key)
 LEFT JOIN core_billing.account_opening_counters c ON c.account_id=f.account_id
 LEFT JOIN core_billing.opening_imports i ON i.migration_id=c.migration_id AND i.source_entity_key=c.source_entity_key
 LEFT JOIN core_billing.opening_import_runs r ON r.migration_id=c.migration_id
 LEFT JOIN core_identity.users u ON u.id=f.user_id
 WHERE c.account_id IS NULL OR i.account_id IS NULL OR r.migration_id IS NULL OR u.id IS NULL
 OR u.personal_account_id<>f.account_id OR c.user_id<>f.user_id
 OR c.used_quota<>f.raw_used_quota OR c.source_row_sha256<>f.source_row_sha256
 OR i.account_id<>f.account_id OR i.source_row_sha256<>c.source_row_sha256
 OR r.source_archive_sha256<>s.source_archive_sha256 OR r.mapping_sha256<>s.mapping_sha256
 OR c.source_archive_sha256<>s.source_archive_sha256 OR c.mapping_sha256<>s.mapping_sha256
 OR r.observed_at<>s.observed_at OR c.observed_at<>s.observed_at
) OR EXISTS (
 SELECT 1 FROM core_history.finance_sources s
 CROSS JOIN LATERAL unnest(s.native_request_ids) sealed(request_id)
 LEFT JOIN core_charging.requests r ON r.id=sealed.request_id
 LEFT JOIN core_history.finance_users f ON f.user_id=r.actor_user_id
 WHERE r.id IS NULL OR (r.state='settled' AND f.user_id IS NOT NULL)
)"#,
        )
        .fetch_one(&mut *tx)
        .await.map_err(sql_failure("historical_coverage"))?;
        if !coverage_ok(!invalid_sources, "historical_coverage") {
            return Err(HistoryError::Unavailable);
        }

        // Owner-attested inactive log identities have no financial membership.
        // Any login, opening, wallet, payment or model activity keeps the original
        // completeness checks in force; inactivity alone never excludes a user.
        let credits = sqlx::query(
            concat!(
                include_str!("history_only_identities.sql"),
                r#", users AS (
 -- A posted wallet opening proves the starting balance independently of whether
 -- lifetime usage was included. Bind the offline receipt to the immutable ledger
 -- operation and the exact account rather than to a particular migration tool.
 WITH posted_openings AS (
   SELECT i.account_id,i.migration_id,i.source_entity_key,i.source_row_sha256,r.observed_at
   FROM core_billing.opening_imports i
   JOIN core_billing.opening_import_runs r USING(migration_id)
   JOIN core_billing.ledger_operations o
     ON o.scope='offline-opening'
     AND o.operation_key=encode(sha256(convert_to(
       jsonb_build_array(i.migration_id,i.source_entity_key)::text,'UTF8')),'hex')
     AND o.request=i.request AND o.result=i.result
   WHERE i.result->>'status'='posted'
     AND i.request @> jsonb_build_object('account_id',i.account_id,
       'migration_id',r.migration_id,'source_entity_key',i.source_entity_key,
       'source_row_sha256',i.source_row_sha256,'source_archive_sha256',r.source_archive_sha256,
       'mapping_sha256',r.mapping_sha256,'observed_at',r.observed_at)
 ), reconciliation_positions AS MATERIALIZED (
   -- Expand each immutable owner receipt once. Without this boundary,
   -- PostgreSQL may repeat the receipt scans for each user's archive scope.
   SELECT p
   FROM core_migration.import_runs m
   CROSS JOIN LATERAL jsonb_array_elements(CASE
     WHEN jsonb_typeof(m.manifest->'positions')='array'
     THEN m.manifest->'positions' ELSE '[]'::jsonb END) p
   WHERE m.manifest @> '{"format_version":1,"scope":"site-finance-usage-reconciliation.v1","credits_per_usd":500000}'::jsonb
     AND m.manifest->>'database'=current_database()
     AND m.manifest->'database_oid'=to_jsonb((SELECT oid::bigint FROM pg_database WHERE datname=current_database()))
     AND jsonb_typeof(p->'used_credits')='number'
 ), reconciliation_candidates AS MATERIALIZED (
   -- Bind the counter to the posted opening and a complete historical scope
   -- before inspecting any archived requests.
   SELECT w.account_id,u.id AS user_id,w.observed_at,p->'used_credits' AS used_credits
   FROM reconciliation_positions
   JOIN posted_openings w ON to_jsonb(w.account_id)=p->'account_id'
   JOIN core_identity.users u ON u.personal_account_id=w.account_id AND to_jsonb(u.id)=p->'user_id'
   JOIN core_history.scope_receipts h ON h.user_id=u.id AND h.owner_account_id=w.account_id
     AND h.token_id IS NULL AND h.complete
   JOIN core_history.sources s ON s.source_id=h.source_id AND to_jsonb(s.source_id)=p->'history_source_id'
     AND s.complete AND s.contract_version='core.history-source.v1'
     AND s.source_namespace LIKE 'legacy.logs:%'
     AND s.source_archive_sha256=h.source_archive_sha256 AND s.mapping_sha256=h.mapping_sha256
     AND s.source_archive_sha256=p->>'history_archive_sha256' AND s.observed_at>=w.observed_at
   WHERE p->>'opening_migration_id'=w.migration_id AND p->>'source_entity_key'=w.source_entity_key
     AND p->>'source_row_sha256'=w.source_row_sha256 AND p->'observed_at'=to_jsonb(w.observed_at)
 ), reconciled_usage AS (
   SELECT c.account_id,min(consumption.used) AS used_credits
   FROM reconciliation_candidates c
   CROSS JOIN LATERAL (
     SELECT COALESCE(sum(l.quota::numeric),0) AS used,
       count(*) FILTER(WHERE l.quota IS NULL OR l.quota<0 OR l.pricing_credits_per_usd IS DISTINCT FROM 500000) AS invalid
     FROM core_history.log_records l WHERE l.user_id=c.user_id AND l.owner_account_id=c.account_id
       AND l.log_type=2 AND l.created_at<=c.observed_at
   ) consumption
   WHERE c.used_credits=to_jsonb(consumption.used) AND consumption.invalid=0
     AND NOT EXISTS (SELECT 1 FROM core_charging.requests r WHERE r.actor_user_id=c.user_id
       AND r.state='settled' AND r.authorized_at<=c.observed_at)
   GROUP BY c.account_id HAVING count(*)=1
 )
 SELECT u.id,u.personal_account_id,coalesce(c.account_id,w.account_id) AS opening_account,
   coalesce(f.normalized_used_credits::numeric, usage.used_credits) AS normalized_used_credits,
   ((c.account_id IS NULL AND w.account_id IS NOT NULL) OR
    (c.user_id=u.id AND i.account_id=c.account_id AND i.source_row_sha256=c.source_row_sha256
    AND r.source_archive_sha256=c.source_archive_sha256 AND r.mapping_sha256=c.mapping_sha256
    AND r.observed_at=c.observed_at)) IS TRUE AS opening_verified,
   EXISTS(SELECT 1 FROM core_billing.opening_imports i WHERE i.account_id=u.personal_account_id) AS imported,
   (EXISTS(SELECT 1 FROM core_identity.audit a WHERE a.actor_user_id=u.id
     AND a.action IN ('user.register','user.bootstrap','installation.first-owner')
     AND a.target->>'user_id'=u.id::text)
    OR (EXISTS(SELECT 1 FROM core_abuse.registration_observations o WHERE o.user_id=u.id)
        AND to_jsonb(u.id) NOT IN (SELECT target_user_id FROM history_identity_mappings))) AS native
 FROM core_identity.users u
 LEFT JOIN posted_openings w ON w.account_id=u.personal_account_id
 LEFT JOIN reconciled_usage usage ON usage.account_id=u.personal_account_id
 LEFT JOIN core_billing.account_opening_counters c ON c.account_id=u.personal_account_id
 LEFT JOIN core_billing.opening_imports i ON i.migration_id=c.migration_id AND i.source_entity_key=c.source_entity_key
 LEFT JOIN core_billing.opening_import_runs r ON r.migration_id=c.migration_id
 LEFT JOIN core_history.finance_users f ON f.user_id=u.id AND f.account_id=u.personal_account_id
 WHERE NOT EXISTS(SELECT 1 FROM history_only h WHERE h.id=u.id)
), wallets AS (
 SELECT u.id,count(l.id) AS buckets,count(b.ledger_account_id) AS balances,
   count(DISTINCT l.bucket) AS distinct_buckets,
   count(l.id) FILTER(WHERE l.bucket IN ('wallet','reserved','debt','affiliate')) AS known_buckets,
   count(l.id) FILTER(WHERE l.bucket='sales_credit') AS sales_credit_count,
   count(l.id) FILTER(WHERE l.bucket='sales_reserved') AS sales_reserved_count,
   COALESCE(sum(b.balance_units::numeric) FILTER(WHERE l.bucket IN ('wallet','sales_credit','debt')),0) AS balance
 FROM users u LEFT JOIN core_billing.ledger_accounts l ON l.owner_account_id=u.personal_account_id
 LEFT JOIN core_billing.balance_state b ON b.ledger_account_id=l.id GROUP BY u.id
), native_usage AS (
 SELECT COALESCE(sum(r.settled::numeric-r.refunded::numeric),0) AS used,
   count(*) FILTER(WHERE r.settled<r.refunded) AS invalid
 FROM core_charging.requests r JOIN users u ON u.id=r.actor_user_id WHERE r.state='settled'
)
SELECT floor(extract(epoch FROM statement_timestamp()))::bigint AS as_of,
 (SELECT count(*) FROM users WHERE (opening_account IS NULL AND (imported OR NOT native))
   OR (opening_account IS NOT NULL AND NOT opening_verified)) AS missing,
 (SELECT count(*) FROM users WHERE opening_verified AND normalized_used_credits IS NULL) AS missing_usage,
 (SELECT count(*) FROM wallets w JOIN users u USING(id)
   WHERE (w.buckets=0 AND u.opening_account IS NOT NULL)
      OR (w.buckets<>0 AND (w.buckets NOT IN (4,6) OR w.balances<>w.buckets
        OR w.distinct_buckets<>w.buckets OR w.known_buckets<>4
        OR w.sales_credit_count<>(w.buckets-4)/2 OR w.sales_reserved_count<>(w.buckets-4)/2))) AS invalid_wallets,
 (SELECT invalid FROM native_usage) AS invalid_usage,
 (COALESCE((SELECT sum(normalized_used_credits::numeric) FROM users),0)
   +(SELECT used FROM native_usage))::text AS used,
 COALESCE((SELECT sum(balance) FROM wallets),0)::text AS balance"#,
            ),
        )
        .fetch_one(&mut *tx)
        .await.map_err(sql_failure("credits"))?;
        let credit_coverage = CreditCoverage {
            unverified_origins: credits.try_get("missing").map_err(sql_failure("decode"))?,
            missing_usage_baselines: credits
                .try_get("missing_usage")
                .map_err(sql_failure("decode"))?,
            incomplete_wallets: credits
                .try_get("invalid_wallets")
                .map_err(sql_failure("decode"))?,
            invalid_settlements: credits
                .try_get("invalid_usage")
                .map_err(sql_failure("decode"))?,
        };
        let origins_verified = coverage_ok(credit_coverage.unverified_origins == 0, "missing");
        let complete_usage = coverage_ok(
            credit_coverage.missing_usage_baselines == 0,
            "missing_usage",
        );
        let valid_settlements =
            coverage_ok(credit_coverage.invalid_settlements == 0, "invalid_usage");
        let wallets_verified =
            coverage_ok(credit_coverage.incomplete_wallets == 0, "invalid_wallets");
        let verified_used = (origins_verified && valid_settlements)
            .then(|| credits.try_get("used"))
            .transpose()
            .map_err(sql_failure("decode"))?;
        let (used, partial_used) = if complete_usage {
            (verified_used, None)
        } else {
            (None, verified_used)
        };
        let balance = (origins_verified && wallets_verified)
            .then(|| credits.try_get("balance"))
            .transpose()
            .map_err(sql_failure("decode"))?;

        // Accepted provider evidence can precede ledger application. Until the
        // exact refund is applied, do not publish an apparently final net payment
        // total. Events of the same refund are deduplicated by provider ID.
        let payments_complete: bool = sqlx::query_scalar(
            "SELECT COALESCE(bool_and(complete),FALSE) FROM core_history.finance_native_payments",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(sql_failure("payment_proof"))?;
        let historical_orders_complete: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS (SELECT 1 FROM core_history.finance_sources s WHERE s.topup_count<>(SELECT count(*) FROM core_history.finance_topups t WHERE t.source_key=s.source_key))",
        )
        .fetch_one(&mut *tx)
        .await.map_err(sql_failure("historical_orders"))?;

        let counts = sqlx::query(concat!(
            include_str!("site_finance_topups.sql"),
            r#"SELECT count(*) FILTER(WHERE classification='unconfirmed')::bigint AS unconfirmed,
 count(*) FILTER(WHERE classification='invalid')::bigint AS invalid
 FROM historical_topups"#,
        ))
        .fetch_one(&mut *tx)
        .await
        .map_err(sql_failure("order_counts"))?;
        let unconfirmed_orders = counts
            .try_get::<i64, _>("unconfirmed")
            .map_err(sql_failure("decode"))?;
        let invalid_orders = counts
            .try_get::<i64, _>("invalid")
            .map_err(sql_failure("decode"))?;
        let order_exceptions = (coverage_ok(historical_orders_complete, "historical_orders")
            && coverage_ok(
                unconfirmed_orders <= MAX_JSON_SAFE_COUNT && invalid_orders <= MAX_JSON_SAFE_COUNT,
                "order_count_range",
            ))
        .then_some(OrderExceptions {
            unconfirmed_orders,
            invalid_orders,
        });
        let payments_complete = coverage_ok(payments_complete, "payment_proof");
        let recharge = match &order_exceptions {
            Some(exceptions) if payments_complete => verified_recharge(&mut tx, exceptions).await?,
            _ => None,
        };
        let result = VerifiedSiteStatistics {
            as_of: credits.try_get("as_of").map_err(sql_failure("decode"))?,
            credits_per_usd: 500_000,
            total_used_credits: used,
            verified_used_credits: partial_used,
            total_balance_credits: balance,
            recharge,
            order_exceptions,
            credit_coverage,
        };
        tx.commit().await.map_err(sql_failure("commit"))?;
        Ok(result)
    }
}

async fn verified_recharge(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    exceptions: &OrderExceptions,
) -> Result<Option<RechargeStatistics>, HistoryError> {
    let rows = sqlx::query(concat!(
        include_str!("site_finance_topups.sql"),
        r#", payments AS (
 SELECT classification,currency,gross_amount_micros AS gross,
   refunded_amount_micros AS refunded,1::bigint AS orders
 FROM historical_topups WHERE classification IN ('cash','virtual')
 UNION ALL
 SELECT CASE WHEN currency='LDC' THEN 'virtual' ELSE 'cash' END,
   currency,gross_amount_micros,refunded_amount_micros,orders
 FROM core_history.finance_native_payments WHERE currency IS NOT NULL
)
SELECT classification,currency,sum(gross)::text AS gross,sum(refunded)::text AS refunded,
 (sum(gross)-sum(refunded))::text AS net,sum(orders)::bigint AS orders
FROM payments GROUP BY classification,currency ORDER BY classification,currency COLLATE "C""#,
    ))
    .fetch_all(&mut **tx)
    .await
    .map_err(sql_failure("currency_totals"))?;
    let mut recharge = RechargeStatistics {
        currencies: Vec::new(),
        virtual_units: Vec::new(),
        confirmed_orders: 0,
        unconfirmed_orders: exceptions.unconfirmed_orders,
        invalid_orders: exceptions.invalid_orders,
    };
    for row in rows {
        let metric = RechargeCurrency {
            currency: row.try_get("currency").map_err(sql_failure("decode"))?,
            gross_amount_micros: row.try_get("gross").map_err(sql_failure("decode"))?,
            refunded_amount_micros: row.try_get("refunded").map_err(sql_failure("decode"))?,
            net_amount_micros: row.try_get("net").map_err(sql_failure("decode"))?,
            orders: row.try_get("orders").map_err(sql_failure("decode"))?,
        };
        let Some(total) = recharge.confirmed_orders.checked_add(metric.orders) else {
            eprintln!("site_statistics_unavailable reason=order_count_overflow");
            return Ok(None);
        };
        if !coverage_ok(total <= MAX_JSON_SAFE_COUNT, "order_count_range") {
            return Ok(None);
        }
        recharge.confirmed_orders = total;
        if row
            .try_get::<String, _>("classification")
            .map_err(sql_failure("decode"))?
            == "virtual"
        {
            recharge.virtual_units.push(metric);
        } else {
            recharge.currencies.push(metric);
        }
    }
    Ok(Some(recharge))
}
