-- Run as a read-only auditor in the Core database. Returns counts only.
-- Native payment evidence and ledger checks do not cover external settlement files.
BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '60s';

WITH refund_totals AS (
    SELECT intent_id, sum(amount_minor) AS amount
    FROM core_payments.provider_refunds GROUP BY intent_id
), reversals AS (
    SELECT parent_journal_id, sum(amount_units) AS units
    FROM core_billing.ledger_journals
    WHERE scope = 'payments' AND kind = 'refund_topup' GROUP BY parent_journal_id
), intents AS (
    SELECT i.*, j.kind, j.scope, j.amount_units,
           coalesce(t.amount, 0) AS provider_refunded,
           coalesce(r.units, 0) AS reversed_units,
           i.credit_units::numeric * (i.credit_quote->>'settlement_per_usd_numerator')::numeric
             * (i.credit_quote->>'discount_numerator')::numeric AS numerator,
           5000::numeric * (i.credit_quote->>'settlement_per_usd_denominator')::numeric
             * (i.credit_quote->>'discount_denominator')::numeric AS denominator
    FROM core_payments.intents i
    LEFT JOIN core_billing.ledger_journals j ON j.id = i.credit_journal_id
    LEFT JOIN refund_totals t ON t.intent_id = i.id
    LEFT JOIN reversals r ON r.parent_journal_id = i.credit_journal_id
)
SELECT currency, count(*) AS intents, count(credit_journal_id) AS credited,
       count(*) FILTER (WHERE provider_transaction IS NULL AND credit_journal_id IS NULL) AS unpaid,
       sum(credit_units) FILTER (WHERE credit_journal_id IS NOT NULL) AS credited_units,
       sum(reversed_units) AS reversed_units,
       count(*) FILTER (WHERE credit_quote->>'kind' IS DISTINCT FROM 'credit_quantity_v1') AS other_quotes,
       count(*) FILTER (WHERE credit_quote->>'kind' = 'credit_quantity_v1' AND
          (denominator <= 0 OR amount_minor IS DISTINCT FROM
           div(2 * numerator + denominator, nullif(2 * denominator, 0)))) AS quote_mismatches,
       count(*) FILTER (WHERE credit_journal_id IS NOT NULL AND
           (scope IS DISTINCT FROM 'payments' OR kind IS DISTINCT FROM 'credit'
            OR amount_units IS DISTINCT FROM credit_units OR provider_transaction IS NULL)) AS credit_mismatches,
       count(*) FILTER (WHERE refunded_minor IS DISTINCT FROM provider_refunded
           OR refunded_minor NOT BETWEEN 0 AND amount_minor
           OR (credit_journal_id IS NOT NULL AND reversed_units IS DISTINCT FROM
               div(2 * credit_units::numeric * refunded_minor + amount_minor, nullif(2 * amount_minor::numeric, 0)))
           OR (credit_journal_id IS NULL AND refunded_minor > 0 AND NOT refund_fenced)) AS refund_mismatches
FROM intents GROUP BY currency ORDER BY currency;

SELECT count(*) AS provider_events,
       count(*) FILTER (WHERE p.id IS NULL OR p.payload_hash IS DISTINCT FROM e.payload_hash
                        OR r.id IS NULL OR r.intent_id IS DISTINCT FROM e.intent_id) AS evidence_gaps,
       (SELECT count(*) FROM core_payments.blocked_refunds) AS blocked_refunds
FROM core_payments.provider_events e
LEFT JOIN core_payments.accepted_proofs p ON (p.channel_id,p.intent_id,p.event_id)
                                         = (e.channel_id,e.intent_id,e.event_id)
LEFT JOIN core_payments.receipts r ON r.id = e.receipt_id;

WITH journals AS (
    SELECT j.id, count(e.journal_id) AS lines, sum(e.delta_units) AS delta
    FROM core_billing.ledger_journals j
    LEFT JOIN core_billing.ledger_entries e ON j.id = e.journal_id GROUP BY j.id
), balances AS (
    SELECT a.id, b.balance_units, coalesce(sum(e.delta_units), 0) AS calculated
    FROM core_billing.ledger_accounts a
    LEFT JOIN core_billing.balance_state b ON b.ledger_account_id = a.id
    LEFT JOIN core_billing.ledger_entries e ON e.ledger_account_id = a.id
    GROUP BY a.id, b.balance_units
)
SELECT (SELECT count(*) FROM journals) AS journals,
       (SELECT count(*) FROM journals WHERE lines < 2 OR delta IS DISTINCT FROM 0) AS unbalanced,
       count(*) AS accounts,
       count(*) FILTER (WHERE balance_units IS DISTINCT FROM calculated) AS balance_mismatches
FROM balances;

WITH holds AS (
    SELECT request_id, sum(captured) AS captured, sum(refunded) AS refunded,
           coalesce(sum(reserved - captured) FILTER (WHERE NOT closed), 0) AS held
    FROM core_charging.ledger_holds GROUP BY request_id
), channels AS (
    SELECT request_id, sum(gross_credits) AS gross, sum(refunded_credits) AS refunded,
           bool_or(unknown_requests > 0) AS unattributed
    FROM core_channels.usage_contributions GROUP BY request_id
)
SELECT r.state, count(*) AS requests,
       count(*) FILTER (WHERE h.held > 0) AS with_open_hold,
       coalesce(sum(h.held), 0) AS held,
       sum(r.settled) AS charged, sum(r.refunded) AS refunded,
       count(*) FILTER (WHERE r.state='settled' AND
          (r.settled <> coalesce(h.captured,0) OR r.refunded <> coalesce(h.refunded,0)
           OR h.held > 0)) AS hold_differences,
       count(*) FILTER (WHERE r.state='settled' AND
          (r.settled <> coalesce(c.gross,0) OR r.refunded <> coalesce(c.refunded,0))) AS channel_differences,
       count(*) FILTER (WHERE r.state='settled' AND c.unattributed
          AND (r.settled > 0 OR r.refunded > 0)) AS unknown_channel_charges,
       coalesce(sum(r.settled - r.refunded) FILTER (WHERE r.state='settled'
          AND c.unattributed),0) AS unknown_channel_net,
       count(*) FILTER (WHERE r.state='settled' AND
          (c.request_id IS NULL OR CASE WHEN c.unattributed THEN c.gross<>0 OR c.refunded<>0
              ELSE r.settled<>c.gross OR r.refunded<>c.refunded END)) AS projection_errors
FROM core_charging.requests r
LEFT JOIN holds h ON h.request_id = r.id
LEFT JOIN channels c ON c.request_id = r.id GROUP BY r.state ORDER BY r.state;

-- A durable proof must have a matching event. Detect duplicate transactions
-- across channels for the same provider account without disclosing identifiers.
WITH repeated AS (
    SELECT provider, environment, merchant, provider_transaction
    FROM core_payments.intents WHERE provider_transaction IS NOT NULL
    GROUP BY provider, environment, merchant, provider_transaction HAVING count(*) > 1
), unpaired AS (
    SELECT p.id FROM core_payments.accepted_proofs p
    LEFT JOIN core_payments.provider_events e ON (e.channel_id,e.intent_id,e.event_id)
                                            = (p.channel_id,p.intent_id,p.event_id)
    WHERE e.receipt_id IS NULL
)
SELECT (SELECT count(*) FROM repeated) AS duplicate_transactions,
       (SELECT count(*) FROM unpaired) AS orphan_proofs,
       count(*) FILTER (WHERE provider_transaction IS NOT NULL
                        AND credit_journal_id IS NULL AND NOT refund_fenced) AS missing_credits,
       count(*) FILTER (WHERE credit_journal_id IS NULL AND provider_transaction IS NULL
                        AND NOT refund_fenced AND created_at < now() - interval '24 hours') AS old_unpaid
FROM core_payments.intents;

-- A checkpoint is not necessarily a receipt for the complete upstream usage.
WITH pending AS (
    SELECT r.id,
           (SELECT coalesce(sum(h.reserved - h.captured),0)
            FROM core_charging.ledger_holds h WHERE h.request_id=r.id AND NOT h.closed) AS held,
           (SELECT bool_or(c.terminal_observed)
            FROM core_model.output_checkpoints c WHERE c.request_id=r.id) AS terminal
    FROM core_charging.requests r WHERE r.state='reconcile'
)
SELECT count(*) AS pending,
       count(*) FILTER (WHERE terminal IS TRUE) AS with_terminal,
       count(*) FILTER (WHERE terminal IS FALSE) AS partial_only,
       count(*) FILTER (WHERE terminal IS NULL) AS no_checkpoint,
       count(*) FILTER (WHERE held > 0) AS open_holds, coalesce(sum(held),0) AS held_units
FROM pending;
ROLLBACK;
