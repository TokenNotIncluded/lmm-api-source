-- Read a reporting-only owner receipt against the original archived order.
-- A missing or conflicting receipt leaves the original classification in force.
WITH payment_evidence AS MATERIALIZED (
 SELECT t.source_key,t.source_order_id,p->>'classification' AS classification,
   p->>'currency' AS currency,p->>'provider' AS provider,p->>'provider_status' AS provider_status,
   p->>'transaction_sha256' AS transaction_sha256,
   CASE WHEN p->>'gross_amount_micros' ~ '^[0-9]{1,18}$'
     THEN (p->>'gross_amount_micros')::numeric END AS gross,
   CASE WHEN p->>'refunded_amount_micros' ~ '^[0-9]{1,18}$'
     THEN (p->>'refunded_amount_micros')::numeric END AS refunded
 FROM core_migration.import_runs m
 JOIN core_history.finance_sources s ON s.source_key=m.manifest->>'source_key'
   AND s.source_archive_sha256=m.manifest->>'source_archive_sha256' AND s.complete
 CROSS JOIN LATERAL jsonb_array_elements(CASE
   WHEN jsonb_typeof(m.manifest->'positions')='array'
   THEN m.manifest->'positions' ELSE '[]'::jsonb END) p
 JOIN core_history.finance_topups t ON t.source_key=s.source_key
   AND to_jsonb(t.source_order_id)=p->'source_order_id'
   AND t.source_row_sha256=p->>'source_row_sha256' AND t.classification='unconfirmed'
 WHERE m.manifest @> '{"format_version":1,"scope":"site-finance-payment-reconciliation.v1"}'::jsonb
   AND m.manifest->>'database'=current_database()
   AND m.manifest->'database_oid'=to_jsonb((SELECT oid::bigint FROM pg_database WHERE datname=current_database()))
   AND p->>'evidence_sha256' ~ '^[0-9a-f]{64}$'
   AND p->>'transaction_sha256' ~ '^[0-9a-f]{64}$'
   AND p->>'provider' IN ('waffo_pancake','epay')
   AND (p->>'classification'<>'excluded'
     OR (p->>'gross_amount_micros' IS NULL AND p->>'refunded_amount_micros' IS NULL))
), unique_payment_evidence AS (
 SELECT e.*,
   count(*) OVER (PARTITION BY e.source_key,e.source_order_id) AS order_matches,
   count(*) OVER (PARTITION BY e.provider,e.transaction_sha256) AS transaction_matches
 FROM payment_evidence e
), verified_payment_evidence AS (
 SELECT e.* FROM unique_payment_evidence e
 WHERE e.order_matches=1 AND e.transaction_matches=1
   AND ((e.classification='cash' AND e.provider_status='succeeded'
         AND e.provider='waffo_pancake' AND e.currency IN ('USD','CNY')
         AND e.gross>0 AND e.refunded BETWEEN 0 AND e.gross)
     OR (e.classification='virtual' AND e.provider_status='paid' AND e.provider='epay' AND e.currency='LDC'
         AND e.gross>0 AND e.refunded BETWEEN 0 AND e.gross)
     OR (e.classification='excluded' AND e.provider='waffo_pancake' AND e.provider_status='canceled'
         AND e.currency IS NULL AND e.gross IS NULL AND e.refunded IS NULL))
   AND NOT EXISTS (
     SELECT 1 FROM core_payments.intents i WHERE i.provider=e.provider
       AND i.credit_journal_id IS NOT NULL
       AND encode(sha256(convert_to(i.provider_transaction,'UTF8')),'hex')=e.transaction_sha256
   )
), historical_topups AS (
 SELECT coalesce(e.classification,t.classification) AS classification,
   coalesce(e.currency,t.currency) AS currency,
   coalesce(e.gross,t.gross_amount_micros::numeric) AS gross_amount_micros,
   coalesce(e.refunded,t.refunded_amount_micros::numeric) AS refunded_amount_micros
 FROM core_history.finance_topups t LEFT JOIN verified_payment_evidence e
   USING(source_key,source_order_id)
)
