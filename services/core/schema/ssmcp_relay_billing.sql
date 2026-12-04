-- Optional SSMCP prepaid traffic, installed explicitly by the schema owner.
CREATE SCHEMA core_ssmcp_relay;
REVOKE ALL ON SCHEMA core_ssmcp_relay FROM PUBLIC;

CREATE TABLE core_ssmcp_relay.sales (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    limit_packs bigint NOT NULL CHECK (limit_packs BETWEEN 0 AND 1000000000),
    sold_packs bigint NOT NULL DEFAULT 0 CHECK (sold_packs >= 0)
);
INSERT INTO core_ssmcp_relay.sales (limit_packs) VALUES (0);

CREATE TABLE core_ssmcp_relay.paid (
    payer bigint PRIMARY KEY REFERENCES core_identity.accounts(id),
    remaining_bytes bigint NOT NULL CHECK (remaining_bytes >= 0)
);

CREATE TABLE core_ssmcp_relay.traffic (
    payer bigint NOT NULL REFERENCES core_identity.accounts(id),
    period date NOT NULL,
    uploaded bigint NOT NULL CHECK (uploaded >= 0),
    downloaded bigint NOT NULL CHECK (downloaded >= 0),
    PRIMARY KEY (payer, period)
);

CREATE TABLE core_ssmcp_relay.reservations (
    event_id text PRIMARY KEY CHECK (event_id ~ '^[0-9a-f]{32}$'),
    subject text NOT NULL,
    payer bigint NOT NULL REFERENCES core_identity.accounts(id),
    period date NOT NULL,
    uploaded boolean NOT NULL,
    bytes bigint NOT NULL CHECK (bytes BETWEEN 1 AND 4194304),
    paid_bytes bigint NOT NULL CHECK (paid_bytes BETWEEN 0 AND bytes)
);

CREATE TABLE core_ssmcp_relay.orders (
    payer bigint NOT NULL REFERENCES core_identity.accounts(id),
    operation_key text NOT NULL CHECK (operation_key ~ '^[0-9a-f]{32}$'),
    journal_id bigint UNIQUE NOT NULL REFERENCES core_billing.ledger_journals(id),
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    PRIMARY KEY (payer, operation_key)
);

CREATE FUNCTION core_ssmcp_relay.relay_identity()
RETURNS TABLE (subject text, actor bigint, payer bigint)
LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT i.subject, u.id, u.personal_account_id
    FROM core_identity.oauth_identities i
    JOIN core_identity.users u ON u.id = i.user_id AND u.active
    JOIN core_identity.accounts a ON a.id = u.personal_account_id AND a.active
    WHERE i.issuer = 'https://github.com' AND i.subject ~ '^[1-9][0-9]{0,19}$'
      AND NOT EXISTS (
          SELECT FROM core_account_links.oauth_states l
          WHERE l.issuer = i.issuer AND l.subject = i.subject AND l.revoked_at IS NOT NULL
      )
$$;

CREATE FUNCTION core_ssmcp_relay.current_month()
RETURNS date LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT date_trunc('month', statement_timestamp() AT TIME ZONE 'UTC')::date
$$;

CREATE FUNCTION core_ssmcp_relay.reserve(meter_subject text, event text, upload boolean, frame_bytes bigint)
RETURNS integer LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    gib CONSTANT bigint := 1073741824;
    period_start date := core_ssmcp_relay.current_month();
    saved core_ssmcp_relay.reservations%ROWTYPE;
    account bigint;
    up_total bigint;
    down_total bigint;
    next_up bigint;
    next_down bigint;
    paid_delta bigint;
BEGIN
    IF meter_subject IS NULL OR meter_subject !~ '^(lmm-)?[1-9][0-9]{0,19}$'
        OR event IS NULL OR event !~ '^[0-9a-f]{32}$'
        OR upload IS NULL OR frame_bytes IS NULL OR frame_bytes NOT BETWEEN 1 AND 4194304 THEN
        RETURN 400;
    END IF;
    IF left(meter_subject, 4) = 'lmm-' THEN
        -- The Meter derives this identifier from the verified LMM OIDC subject.
        IF substring(meter_subject FROM 5)::numeric > 9223372036854775807 THEN RETURN 400; END IF;
        SELECT u.personal_account_id INTO account FROM core_identity.users u
        JOIN core_identity.accounts a ON a.id = u.personal_account_id AND a.active
        WHERE u.id = substring(meter_subject FROM 5)::bigint AND u.active;
    ELSE
        SELECT payer INTO account FROM core_ssmcp_relay.relay_identity() WHERE subject = meter_subject;
    END IF;
    IF NOT FOUND THEN RETURN 403; END IF;
    PERFORM pg_advisory_xact_lock(hashtextextended('ssmcp-relay-event:' || event, 0));
    SELECT * INTO saved FROM core_ssmcp_relay.reservations WHERE event_id = event;
    IF FOUND THEN
        IF (saved.subject, saved.payer, saved.uploaded, saved.bytes) = (meter_subject, account, upload, frame_bytes) THEN
            RETURN 204;
        END IF;
        RETURN 409;
    END IF;

    PERFORM pg_advisory_xact_lock(hashtextextended('ssmcp-relay-wallet:' || account, 0));
    SELECT uploaded, downloaded INTO up_total, down_total FROM core_ssmcp_relay.traffic
        WHERE payer = account AND period = period_start;
    up_total := coalesce(up_total, 0);
    down_total := coalesce(down_total, 0);
    next_up := up_total + CASE WHEN upload THEN frame_bytes ELSE 0 END;
    next_down := down_total + CASE WHEN upload THEN 0 ELSE frame_bytes END;
    paid_delta := greatest(next_up, next_down, gib) - greatest(up_total, down_total, gib);
    IF paid_delta > 0 THEN
        UPDATE core_ssmcp_relay.paid SET remaining_bytes = remaining_bytes - paid_delta
            WHERE payer = account AND remaining_bytes >= paid_delta;
        IF NOT FOUND THEN RETURN 402; END IF;
    END IF;
    INSERT INTO core_ssmcp_relay.traffic VALUES (account, period_start, next_up, next_down)
    ON CONFLICT (payer, period) DO UPDATE SET uploaded = excluded.uploaded, downloaded = excluded.downloaded;
    INSERT INTO core_ssmcp_relay.reservations VALUES (event, meter_subject, account, period_start, upload, frame_bytes, paid_delta);
    RETURN 204;
END;
$$;

CREATE FUNCTION core_ssmcp_relay.overview(user_id bigint)
RETURNS jsonb LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT jsonb_build_object(
        'linked', true,
        'can_manage', u.platform_role IN ('admin', 'superadmin'),
        'limit_packs', CASE WHEN u.platform_role IN ('admin', 'superadmin') THEN s.limit_packs END,
        'sold_packs', CASE WHEN u.platform_role IN ('admin', 'superadmin') THEN s.sold_packs END,
        'available_packs', greatest(s.limit_packs - s.sold_packs, 0),
        'free_remaining_bytes', greatest(1073741824 - greatest(t.uploaded, t.downloaded, 0), 0),
        'paid_remaining_bytes', coalesce(p.remaining_bytes, 0)
    )
    FROM core_identity.users u CROSS JOIN core_ssmcp_relay.sales s
    LEFT JOIN core_ssmcp_relay.paid p ON p.payer = u.personal_account_id
    LEFT JOIN core_ssmcp_relay.traffic t ON t.payer = u.personal_account_id AND t.period = core_ssmcp_relay.current_month()
    WHERE u.id = user_id AND u.active
$$;

CREATE FUNCTION core_ssmcp_relay.set_limit(actor_id bigint, max_packs bigint)
RETURNS integer LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF max_packs IS NULL OR max_packs NOT BETWEEN 0 AND 1000000000 THEN RETURN 400; END IF;
    PERFORM FROM core_ssmcp_relay.sales WHERE singleton FOR UPDATE;
    PERFORM FROM core_identity.users WHERE id = actor_id AND active AND platform_role IN ('admin', 'superadmin') FOR SHARE;
    IF NOT FOUND THEN RETURN 403; END IF;
    UPDATE core_ssmcp_relay.sales SET limit_packs = max_packs WHERE singleton;
    RETURN 204;
END;
$$;

CREATE FUNCTION core_ssmcp_relay.buy(actor_id bigint, operation text)
RETURNS integer LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    account bigint;
    policy core_ssmcp_relay.sales%ROWTYPE;
    receipt jsonb;
BEGIN
    IF operation IS NULL OR operation !~ '^[0-9a-f]{32}$' THEN RETURN 400; END IF;
    -- Lock inventory before checking the order so simultaneous purchases share one cap.
    SELECT * INTO STRICT policy FROM core_ssmcp_relay.sales WHERE singleton FOR UPDATE;
    SELECT u.personal_account_id INTO account FROM core_identity.users u
    JOIN core_identity.accounts a ON a.id = u.personal_account_id AND a.active
    WHERE u.id = actor_id AND u.active;
    IF NOT FOUND THEN RETURN 403; END IF;
    IF EXISTS (SELECT FROM core_ssmcp_relay.orders WHERE payer = account AND operation_key = operation) THEN
        RETURN 204;
    END IF;
    IF policy.sold_packs >= policy.limit_packs THEN RETURN 409; END IF;
    PERFORM pg_advisory_xact_lock(hashtextextended('ssmcp-relay-wallet:' || account, 0));
    receipt := core_billing.post_ledger(jsonb_build_object(
        'scope', 'ssmcp-traffic-pack',
        'operation_key', account || ':' || operation,
        'actor_user_id', actor_id,
        'reason', 'SSMCP relay traffic pack: 1 GiB',
        'action', jsonb_build_object('kind', 'charge', 'account_id', account, 'amount_units', 500000)
    ));
    IF receipt->>'status' IS DISTINCT FROM 'posted' THEN
        IF receipt->>'code' = 'insufficient_funds' THEN RETURN 402; END IF;
        RAISE EXCEPTION 'SSMCP pack wallet charge did not post';
    END IF;
    INSERT INTO core_ssmcp_relay.orders VALUES (account, operation, (receipt->>'journal_id')::bigint);
    INSERT INTO core_ssmcp_relay.paid (payer, remaining_bytes) VALUES (account, 1073741824)
        ON CONFLICT (payer) DO UPDATE SET remaining_bytes = paid.remaining_bytes + excluded.remaining_bytes;
    UPDATE core_ssmcp_relay.sales SET sold_packs = sold_packs + 1 WHERE singleton;
    RETURN 204;
END;
$$;

REVOKE ALL ON ALL FUNCTIONS IN SCHEMA core_ssmcp_relay FROM PUBLIC;
