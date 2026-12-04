-- Optional relay billing upgrade. Install after ssmcp_relay_billing.sql and
-- commerce_partial_refunds.sql. The installation owner binds a regular SKU
-- before publication. Store remains the authority for price, inventory and orders.
CREATE TABLE core_ssmcp_relay.store_skus (
    shop_id text NOT NULL CHECK (shop_id ~ '^[0-9a-f]{64}$'),
    variant_id text NOT NULL CHECK (length(variant_id) BETWEEN 1 AND 128),
    seller_account_id bigint NOT NULL REFERENCES core_identity.accounts(id),
    PRIMARY KEY (shop_id, variant_id)
);

CREATE TABLE core_ssmcp_relay.store_grants (
    order_id bigint PRIMARY KEY REFERENCES core_commerce.orders(id),
    payer bigint NOT NULL REFERENCES core_identity.accounts(id),
    granted_packs bigint NOT NULL CHECK (granted_packs BETWEEN 1 AND 8589934591),
    retired_packs bigint NOT NULL DEFAULT 0 CHECK (retired_packs BETWEEN 0 AND granted_packs)
);

CREATE FUNCTION core_ssmcp_relay.retire_store_packs(order_key bigint, retired bigint)
RETURNS void LANGUAGE plpgsql SET search_path = pg_catalog AS $$
DECLARE
    grant_row core_ssmcp_relay.store_grants%ROWTYPE;
    debit bigint;
BEGIN
    SELECT * INTO grant_row FROM core_ssmcp_relay.store_grants WHERE order_id = order_key FOR UPDATE;
    IF NOT FOUND THEN RETURN; END IF;
    retired := coalesce(retired, grant_row.granted_packs);
    IF retired <= grant_row.retired_packs THEN RETURN; END IF;
    IF retired > grant_row.granted_packs THEN
        RAISE EXCEPTION 'refund retires more relay packs than purchased' USING ERRCODE = 'P1001';
    END IF;
    debit := (retired - grant_row.retired_packs) * 1073741824;
    PERFORM pg_advisory_xact_lock(hashtextextended('ssmcp-relay-wallet:' || grant_row.payer, 0));
    UPDATE core_ssmcp_relay.paid SET remaining_bytes = remaining_bytes - debit
      WHERE payer = grant_row.payer AND remaining_bytes >= debit;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'insufficient unused relay traffic for refund' USING ERRCODE = 'P1090';
    END IF;
    UPDATE core_ssmcp_relay.store_grants SET retired_packs = retired WHERE order_id = order_key;
END;
$$;

CREATE FUNCTION core_ssmcp_relay.on_store_order()
RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    packs bigint;
    retired bigint;
    bytes bigint;
BEGIN
    IF NEW.state = 'refunded' THEN
        PERFORM core_ssmcp_relay.retire_store_packs(NEW.id, NULL);
        RETURN NULL;
    END IF;
    IF NEW.state <> 'settled' OR NOT EXISTS (
        SELECT FROM core_ssmcp_relay.store_skus sku
        WHERE sku.shop_id = NEW.shop_id AND sku.variant_id = NEW.economics #>> '{snapshot,variant_id}'
          AND sku.seller_account_id = NEW.seller_account_id
    ) THEN
        RETURN NULL;
    END IF;
    packs := (NEW.economics #>> '{snapshot,quantity}')::bigint;
    IF packs IS NULL OR packs NOT BETWEEN 1 AND 8589934591 OR NOT EXISTS (
        SELECT FROM core_identity.users u
        WHERE u.id = NEW.actor_user_id AND u.personal_account_id = NEW.buyer_account_id
    ) THEN
        RAISE EXCEPTION 'relay purchase requires a personal account and a valid quantity' USING ERRCODE = 'P1001';
    END IF;
    SELECT retired_quantity INTO retired FROM core_commerce.refund_totals WHERE order_id = NEW.id;
    retired := coalesce(retired, 0);
    INSERT INTO core_ssmcp_relay.store_grants(order_id, payer, granted_packs, retired_packs)
        VALUES (NEW.id, NEW.buyer_account_id, packs, retired);
    bytes := (packs - retired) * 1073741824;
    PERFORM pg_advisory_xact_lock(hashtextextended('ssmcp-relay-wallet:' || NEW.buyer_account_id, 0));
    INSERT INTO core_ssmcp_relay.paid (payer, remaining_bytes) VALUES (NEW.buyer_account_id, bytes)
        ON CONFLICT (payer) DO UPDATE SET remaining_bytes = paid.remaining_bytes + excluded.remaining_bytes;
    RETURN NULL;
END;
$$;

CREATE FUNCTION core_ssmcp_relay.on_store_return()
RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    PERFORM core_ssmcp_relay.retire_store_packs(NEW.order_id, NEW.retired_quantity);
    RETURN NULL;
END;
$$;

CREATE TRIGGER ssmcp_relay_store_settlement AFTER UPDATE OF state ON core_commerce.orders
    FOR EACH ROW WHEN (OLD.state IS DISTINCT FROM NEW.state)
    EXECUTE FUNCTION core_ssmcp_relay.on_store_order();
CREATE TRIGGER ssmcp_relay_store_return AFTER UPDATE OF retired_quantity ON core_commerce.refund_totals
    FOR EACH ROW WHEN (NEW.retired_quantity > OLD.retired_quantity)
    EXECUTE FUNCTION core_ssmcp_relay.on_store_return();

CREATE OR REPLACE FUNCTION core_ssmcp_relay.overview(user_id bigint)
RETURNS jsonb LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT jsonb_build_object(
        'free_remaining_bytes', greatest(1073741824 - greatest(t.uploaded, t.downloaded, 0), 0),
        'paid_remaining_bytes', coalesce(p.remaining_bytes, 0)
    )
    FROM core_identity.users u
    LEFT JOIN core_ssmcp_relay.paid p ON p.payer = u.personal_account_id
    LEFT JOIN core_ssmcp_relay.traffic t ON t.payer = u.personal_account_id AND t.period = core_ssmcp_relay.current_month()
    WHERE u.id = user_id AND u.active
$$;

-- Preserve historical orders and credits. Retire both independent sales writes.
DROP FUNCTION core_ssmcp_relay.buy(bigint,text);
DROP FUNCTION core_ssmcp_relay.set_limit(bigint,bigint);
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA core_ssmcp_relay FROM PUBLIC;
