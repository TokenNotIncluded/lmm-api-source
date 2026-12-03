-- Optional SSMCP relay billing, installed explicitly by the schema owner.
CREATE SCHEMA core_ssmcp_relay;
REVOKE ALL ON SCHEMA core_ssmcp_relay FROM PUBLIC;

CREATE TABLE core_ssmcp_relay.tariff (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    credits_per_gib bigint NOT NULL CHECK (credits_per_gib BETWEEN 0 AND 9007199254740991)
);

CREATE TABLE core_ssmcp_relay.accounts (
    meter_subject text PRIMARY KEY CHECK (meter_subject ~ '^[1-9][0-9]{0,19}$'),
    user_id bigint UNIQUE NOT NULL REFERENCES core_identity.users(id),
    enabled boolean NOT NULL DEFAULT true
);

CREATE TABLE core_ssmcp_relay.traffic (
    payer_account_id bigint NOT NULL REFERENCES core_identity.accounts(id),
    period date NOT NULL,
    uploaded_bytes bigint NOT NULL CHECK (uploaded_bytes >= 0),
    downloaded_bytes bigint NOT NULL CHECK (downloaded_bytes >= 0),
    fractional_credits bigint NOT NULL CHECK (fractional_credits BETWEEN 0 AND 1073741823),
    PRIMARY KEY (payer_account_id, period)
);

CREATE TABLE core_ssmcp_relay.reservations (
    event_id text PRIMARY KEY CHECK (event_id ~ '^[0-9a-f]{32}$'),
    meter_subject text NOT NULL,
    payer_account_id bigint NOT NULL REFERENCES core_identity.accounts(id),
    period date NOT NULL,
    uploaded boolean NOT NULL,
    bytes bigint NOT NULL CHECK (bytes BETWEEN 1 AND 4194304),
    billable_bytes bigint NOT NULL CHECK (billable_bytes BETWEEN 0 AND bytes),
    credits_per_gib bigint NOT NULL,
    charged_credits bigint NOT NULL CHECK (charged_credits >= 0),
    journal_id bigint REFERENCES core_billing.ledger_journals(id),
    CHECK ((charged_credits = 0) = (journal_id IS NULL))
);

CREATE FUNCTION core_ssmcp_relay.reserve(subject text, event text, upload boolean, frame_bytes bigint)
RETURNS integer LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    gib CONSTANT bigint := 1073741824;
    billing_month date := date_trunc('month', statement_timestamp() AT TIME ZONE 'UTC')::date;
    saved core_ssmcp_relay.reservations%ROWTYPE;
    totals core_ssmcp_relay.traffic%ROWTYPE;
    actor bigint;
    payer bigint;
    tariff_credits bigint;
    billable bigint;
    contribution numeric;
    debit bigint;
    receipt jsonb;
BEGIN
    IF subject IS NULL OR subject !~ '^[1-9][0-9]{0,19}$'
        OR event IS NULL OR event !~ '^[0-9a-f]{32}$'
        OR upload IS NULL OR frame_bytes IS NULL OR frame_bytes NOT BETWEEN 1 AND 4194304 THEN
        RETURN 400;
    END IF;
    PERFORM pg_advisory_xact_lock(hashtextextended('ssmcp-relay-event:' || event, 0));
    SELECT * INTO saved FROM core_ssmcp_relay.reservations WHERE event_id = event;
    IF FOUND THEN
        IF (saved.meter_subject, saved.uploaded, saved.bytes) = (subject, upload, frame_bytes) THEN
            RETURN 204;
        END IF;
        RETURN 409;
    END IF;

    SELECT u.id, u.personal_account_id INTO actor, payer
      FROM core_ssmcp_relay.accounts binding
      JOIN core_identity.users u ON u.id = binding.user_id
      JOIN core_identity.accounts a ON a.id = u.personal_account_id
     WHERE binding.meter_subject = subject AND binding.enabled AND u.active AND a.active
     FOR SHARE OF binding, u, a;
    IF NOT FOUND THEN RETURN 403; END IF;

    SELECT credits_per_gib INTO tariff_credits FROM core_ssmcp_relay.tariff WHERE singleton FOR SHARE;
    IF NOT FOUND THEN RETURN 503; END IF;

    -- Serialize directional counters and money for this personal wallet.
    PERFORM pg_advisory_xact_lock(hashtextextended('ssmcp-relay-wallet:' || payer, 0));
    SELECT * INTO totals FROM core_ssmcp_relay.traffic
        WHERE payer_account_id = payer AND period = billing_month FOR UPDATE;
    IF NOT FOUND THEN
        totals.uploaded_bytes := 0;
        totals.downloaded_bytes := 0;
        totals.fractional_credits := 0;
    END IF;
    billable := greatest(
        totals.uploaded_bytes + CASE WHEN upload THEN frame_bytes ELSE 0 END,
        totals.downloaded_bytes + CASE WHEN upload THEN 0 ELSE frame_bytes END
    ) - greatest(totals.uploaded_bytes, totals.downloaded_bytes);
    contribution := billable::numeric * tariff_credits + totals.fractional_credits;
    debit := div(contribution, gib)::bigint;

    IF debit > 0 THEN
        receipt := core_billing.post_ledger(jsonb_build_object(
            'scope', 'ssmcp-relay',
            'operation_key', event,
            'actor_user_id', actor,
            'reason', 'SSMCP MCP relay traffic',
            'action', jsonb_build_object('kind', 'charge', 'account_id', payer, 'amount_units', debit)
        ));
        IF receipt->>'status' <> 'posted' THEN
            IF receipt->>'code' = 'insufficient_funds' THEN RETURN 402; END IF;
            RAISE EXCEPTION 'SSMCP relay wallet charge did not post';
        END IF;
    END IF;

    INSERT INTO core_ssmcp_relay.traffic VALUES (
        payer, billing_month,
        totals.uploaded_bytes + CASE WHEN upload THEN frame_bytes ELSE 0 END,
        totals.downloaded_bytes + CASE WHEN upload THEN 0 ELSE frame_bytes END,
        mod(contribution, gib)::bigint
    )
    ON CONFLICT (payer_account_id, period) DO UPDATE SET
        uploaded_bytes = excluded.uploaded_bytes,
        downloaded_bytes = excluded.downloaded_bytes,
        fractional_credits = excluded.fractional_credits;

    INSERT INTO core_ssmcp_relay.reservations VALUES (
        event, subject, payer, billing_month, upload, frame_bytes, billable, tariff_credits,
        debit, (receipt->>'journal_id')::bigint
    );
    RETURN 204;
END;
$$;
REVOKE ALL ON FUNCTION core_ssmcp_relay.reserve(text, text, boolean, bigint) FROM PUBLIC;
