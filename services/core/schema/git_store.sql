-- Additive Core92 -> Core93: independent Git shop custody and funding.
-- Existing migration bytes and ordinary Commerce order semantics are unchanged.
CREATE SCHEMA core_gitstore;
CREATE TABLE core_gitstore.merchant_versions (
    seller_account_id BIGINT NOT NULL REFERENCES core_identity.accounts(id),
    revision BIGINT NOT NULL CHECK(revision>0),
    public_config JSONB NOT NULL CHECK(jsonb_typeof(public_config)='object'),
    encrypted_secret BYTEA NOT NULL CHECK(octet_length(encrypted_secret) BETWEEN 44 AND 4124),
    PRIMARY KEY(seller_account_id,revision)
);
CREATE TABLE core_gitstore.merchant_heads (
    seller_account_id BIGINT PRIMARY KEY REFERENCES core_identity.accounts(id),
    revision BIGINT NOT NULL CHECK(revision>0),
    config_revision BIGINT NOT NULL,
    enabled BOOLEAN NOT NULL,
    FOREIGN KEY(seller_account_id,config_revision)
        REFERENCES core_gitstore.merchant_versions(seller_account_id,revision)
);
CREATE TABLE core_gitstore.quotes (
    id TEXT PRIMARY KEY CHECK(id ~ '^[a-f0-9]{64}$'),
    basis JSONB NOT NULL CHECK(jsonb_typeof(basis)='object'),
    buyer_account_id BIGINT NOT NULL REFERENCES core_identity.accounts(id),
    seller_account_id BIGINT NOT NULL REFERENCES core_identity.accounts(id),
    platform_account_id BIGINT NOT NULL REFERENCES core_identity.accounts(id),
    fee_basis_points BIGINT NOT NULL CHECK(fee_basis_points BETWEEN 0 AND 10000),
    fee_credits BIGINT NOT NULL CHECK(fee_credits>=0),
    seller_credits BIGINT NOT NULL CHECK(seller_credits>=0),
    merchant_revision BIGINT,
    quoted_minor BIGINT CHECK(quoted_minor>0),
    expires_at BIGINT NOT NULL CHECK(expires_at>0),
    FOREIGN KEY(seller_account_id,merchant_revision)
        REFERENCES core_gitstore.merchant_versions(seller_account_id,revision),
    CHECK((merchant_revision IS NULL)=(quoted_minor IS NULL))
);
CREATE TABLE core_gitstore.orders (
    id TEXT PRIMARY KEY CHECK(id ~ '^[a-f0-9]{64}$'),
    command JSONB NOT NULL CHECK(jsonb_typeof(command)='object'),
    command_sha256 BYTEA NOT NULL CHECK(octet_length(command_sha256)=32),
    quote_id TEXT NOT NULL REFERENCES core_gitstore.quotes(id),
    buyer_account_id BIGINT NOT NULL REFERENCES core_identity.accounts(id),
    seller_account_id BIGINT NOT NULL REFERENCES core_identity.accounts(id),
    platform_account_id BIGINT NOT NULL REFERENCES core_identity.accounts(id),
    fee_basis_points BIGINT NOT NULL CHECK(fee_basis_points BETWEEN 0 AND 10000),
    gross_credits BIGINT NOT NULL CHECK(gross_credits>0),
    fee_credits BIGINT NOT NULL CHECK(fee_credits>=0),
    seller_credits BIGINT NOT NULL CHECK(seller_credits>=0),
    payment_method TEXT NOT NULL CHECK(payment_method IN ('balance','seller_epay')),
    merchant_revision BIGINT,
    quoted_minor BIGINT CHECK(quoted_minor>0),
    state TEXT NOT NULL CHECK(state IN ('pending','paid','settled','rejected')),
    reserve_journal_id BIGINT UNIQUE REFERENCES core_billing.ledger_journals(id),
    payment_receipt JSONB NOT NULL CHECK(jsonb_typeof(payment_receipt)='object'),
    settlement_receipt JSONB CHECK(jsonb_typeof(settlement_receipt)='object'),
    delivery_reference TEXT CHECK(delivery_reference ~ '^[a-f0-9]{64}$'),
    FOREIGN KEY(seller_account_id,merchant_revision)
        REFERENCES core_gitstore.merchant_versions(seller_account_id,revision),
    CHECK(gross_credits=fee_credits+seller_credits),
    CHECK(fee_credits=floor(gross_credits::NUMERIC*fee_basis_points/10000)::BIGINT),
    CHECK((payment_method='seller_epay')=(merchant_revision IS NOT NULL)),
    CHECK((merchant_revision IS NULL)=(quoted_minor IS NULL)),
    CHECK(state<>'pending' OR payment_method='seller_epay'),
    CHECK(state='rejected' OR reserve_journal_id IS NOT NULL
        OR (payment_method='seller_epay' AND fee_credits=0)),
    CHECK((state='settled')=(settlement_receipt IS NOT NULL AND delivery_reference IS NOT NULL))
);
CREATE INDEX gitstore_pending_merchant ON core_gitstore.orders(seller_account_id)
    WHERE payment_method='seller_epay' AND state='pending';
CREATE TABLE core_gitstore.payment_bases (
    order_id TEXT PRIMARY KEY REFERENCES core_gitstore.orders(id),
    provider_endpoint TEXT NOT NULL,
    merchant_id TEXT NOT NULL,
    provider_payment_id TEXT NOT NULL,
    charged_minor BIGINT NOT NULL CHECK(charged_minor>0),
    currency TEXT NOT NULL CHECK(currency='CNY'),
    facts_sha256 BYTEA NOT NULL CHECK(octet_length(facts_sha256)=32),
    signed_payload BYTEA NOT NULL CHECK(octet_length(signed_payload) BETWEEN 1 AND 32768),
    signature BYTEA NOT NULL CHECK(octet_length(signature) BETWEEN 1 AND 2048),
    UNIQUE(provider_endpoint,merchant_id,provider_payment_id)
);
CREATE TABLE core_gitstore.rejections (
    id TEXT PRIMARY KEY CHECK(id ~ '^[a-f0-9]{64}$'),
    command JSONB NOT NULL CHECK(jsonb_typeof(command)='object'),
    command_sha256 BYTEA NOT NULL CHECK(octet_length(command_sha256)=32),
    receipt JSONB NOT NULL CHECK(receipt->>'outcome'='rejected')
);
CREATE FUNCTION core_gitstore.guard_head() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
    IF TG_OP='DELETE' OR NEW.seller_account_id<>OLD.seller_account_id
        OR NEW.revision<>OLD.revision+1 THEN
        RAISE EXCEPTION 'invalid merchant revision' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER merchant_head_guard BEFORE UPDATE OR DELETE ON core_gitstore.merchant_heads
    FOR EACH ROW EXECUTE FUNCTION core_gitstore.guard_head();
CREATE FUNCTION core_gitstore.guard_order() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
    IF TG_OP='DELETE' OR (to_jsonb(NEW)-'state'-'payment_receipt'-'settlement_receipt'-'delivery_reference')
        IS DISTINCT FROM (to_jsonb(OLD)-'state'-'payment_receipt'-'settlement_receipt'-'delivery_reference') THEN
        RAISE EXCEPTION 'immutable Git store order' USING ERRCODE='23514';
    END IF;
    IF OLD.state='pending' AND NEW.state='paid' THEN
        IF OLD.payment_method<>'seller_epay'
            OR NOT EXISTS(SELECT FROM core_gitstore.payment_bases b WHERE b.order_id=OLD.id)
            OR NEW.payment_receipt-'outcome' IS DISTINCT FROM OLD.payment_receipt-'outcome'
            OR NEW.payment_receipt->>'outcome'<>'succeeded'
            OR NEW.settlement_receipt IS NOT NULL OR NEW.delivery_reference IS NOT NULL THEN
            RAISE EXCEPTION 'unverified Git store payment' USING ERRCODE='23514';
        END IF;
    ELSIF OLD.state='paid' AND NEW.state='settled' THEN
        IF NEW.payment_receipt IS DISTINCT FROM OLD.payment_receipt
            OR NEW.settlement_receipt IS NULL OR NEW.delivery_reference IS NULL THEN
            RAISE EXCEPTION 'invalid Git store settlement' USING ERRCODE='23514';
        END IF;
    ELSE
        RAISE EXCEPTION 'invalid Git store transition' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER gitstore_order_guard BEFORE UPDATE OR DELETE ON core_gitstore.orders
    FOR EACH ROW EXECUTE FUNCTION core_gitstore.guard_order();
CREATE TRIGGER merchant_versions_immutable BEFORE UPDATE OR DELETE ON core_gitstore.merchant_versions
    FOR EACH ROW EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER quotes_immutable BEFORE UPDATE OR DELETE ON core_gitstore.quotes
    FOR EACH ROW EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER payment_bases_immutable BEFORE UPDATE OR DELETE ON core_gitstore.payment_bases
    FOR EACH ROW EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER rejections_immutable BEFORE UPDATE OR DELETE ON core_gitstore.rejections
    FOR EACH ROW EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER merchant_versions_no_truncate BEFORE TRUNCATE ON core_gitstore.merchant_versions
    FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER merchant_heads_no_truncate BEFORE TRUNCATE ON core_gitstore.merchant_heads
    FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER quotes_no_truncate BEFORE TRUNCATE ON core_gitstore.quotes
    FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER orders_no_truncate BEFORE TRUNCATE ON core_gitstore.orders
    FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER payment_bases_no_truncate BEFORE TRUNCATE ON core_gitstore.payment_bases
    FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER rejections_no_truncate BEFORE TRUNCATE ON core_gitstore.rejections
    FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
REVOKE ALL ON SCHEMA core_gitstore FROM PUBLIC;
REVOKE ALL ON ALL TABLES IN SCHEMA core_gitstore FROM PUBLIC;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA core_gitstore FROM PUBLIC;

-- The exact reviewed ledger implementation follows, with an additional closed
-- Git store scope guarded against its frozen order. No generic ledger RPC is
-- added and no legacy migration/function source is modified in place.

CREATE OR REPLACE FUNCTION core_billing.post_ledger(p_request JSONB) RETURNS JSONB
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    op_scope TEXT := p_request->>'scope';
    op_key TEXT := p_request->>'operation_key';
    action JSONB := p_request->'action';
    action_kind TEXT := p_request->'action'->>'kind';
    prior core_billing.ledger_operations%ROWTYPE;
    original core_billing.ledger_journals%ROWTYPE;
    split_platform BIGINT; split_fee BIGINT; split_bps BIGINT;
    payer BIGINT; payee BIGINT; held BIGINT; revenue BIGINT; clearing BIGINT; debt_id BIGINT;
    repayment BIGINT; debt_balance BIGINT; adjusted_legs JSONB;
    legacy_wallet BIGINT; legacy_reserved BIGINT; legacy_cash BIGINT; legacy_proof JSONB;
    refund_ref TEXT; refund_wallet BIGINT; refund_debt BIGINT; refund_wallet_units BIGINT;
    refund_recipient_debt BIGINT; original_debt_repayment NUMERIC;
    amount BIGINT; parent_id BIGINT; posted_id BIGINT; refunded NUMERIC;
    payment_ref TEXT; legs JSONB; leg JSONB; result JSONB; err TEXT; violated TEXT;
BEGIN
    IF current_setting('transaction_isolation') NOT IN ('read committed', 'serializable') THEN
        RAISE EXCEPTION 'ledger requires read committed or serializable' USING ERRCODE = 'P1000';
    END IF;
    IF NOT COALESCE(jsonb_typeof(p_request) = 'object'
        AND octet_length(p_request::TEXT) <= 8192
        AND jsonb_typeof(p_request->'scope') = 'string'
        AND op_scope ~ '^[A-Za-z0-9._:/-]{1,64}$'
        AND jsonb_typeof(p_request->'operation_key') = 'string'
        AND op_key ~ '^[A-Za-z0-9._:/-]{1,128}$'
        AND jsonb_typeof(p_request->'reason') = 'string'
        AND length(p_request->>'reason') BETWEEN 1 AND 512
        AND action_kind IN ('gift', 'credit', 'transfer', 'charge', 'reserve', 'legacy_wallet_reserve', 'capture', 'commerce_capture', 'split_commerce_capture', 'claim_affiliate', 'release', 'refund', 'refund_topup', 'refund_commerce', 'reverse'), FALSE)
    THEN
        RAISE EXCEPTION 'invalid ledger request' USING ERRCODE = 'P1000';
    END IF;
    -- JSON array encoding makes the key unambiguous. Hash collisions only serialize work.
    PERFORM pg_advisory_xact_lock(hashtextextended(jsonb_build_array('lmm-ledger-v1', op_scope, op_key)::TEXT, 0));
    SELECT * INTO prior FROM core_billing.ledger_operations WHERE scope = op_scope AND operation_key = op_key;
    IF FOUND THEN
        IF prior.request IS DISTINCT FROM p_request THEN
            RAISE EXCEPTION 'operation key has different parameters' USING ERRCODE = 'P1001';
        END IF;
        RETURN prior.result;
    END IF;

    -- Expected business failures roll back every posting in this subtransaction,
    -- then store a rejected result outside it. Unexpected failures abort everything.
    BEGIN
        IF action_kind IN ('gift', 'credit', 'transfer', 'charge', 'reserve', 'legacy_wallet_reserve', 'capture', 'commerce_capture', 'split_commerce_capture', 'claim_affiliate', 'refund', 'refund_topup') THEN
            amount := (action->>'amount_units')::BIGINT;
            IF amount IS NULL OR amount < 0 OR (amount = 0 AND action_kind NOT IN ('capture','split_commerce_capture')) THEN
                RAISE EXCEPTION 'invalid amount' USING ERRCODE = 'P1000';
            END IF;
        END IF;
        SELECT id INTO STRICT revenue FROM core_billing.ledger_accounts WHERE bucket = 'revenue';
        SELECT id INTO STRICT clearing FROM core_billing.ledger_accounts WHERE bucket = 'clearing';

        IF action_kind IN ('capture', 'commerce_capture', 'split_commerce_capture', 'release', 'refund', 'refund_topup', 'refund_commerce', 'reverse') THEN
            parent_id := CASE WHEN action_kind IN ('capture', 'commerce_capture', 'split_commerce_capture', 'release')
                THEN (action->>'reservation_journal_id')::BIGINT ELSE (action->>'journal_id')::BIGINT END;
            SELECT * INTO original FROM core_billing.ledger_journals WHERE id = parent_id FOR NO KEY UPDATE;
            IF NOT FOUND THEN RAISE EXCEPTION 'original not found' USING ERRCODE = 'P1002'; END IF;
        END IF;

        IF action_kind = 'gift' THEN
            payer := clearing;
            SELECT id INTO payee FROM core_billing.ledger_accounts
                WHERE owner_account_id = (action->>'account_id')::BIGINT AND bucket = 'wallet';
        ELSIF action_kind = 'credit' THEN
            payer := clearing;
            SELECT id INTO payee FROM core_billing.ledger_accounts
                WHERE owner_account_id = (action->>'account_id')::BIGINT AND bucket = 'wallet';
            payment_ref := action->>'payment_reference';
            IF payment_ref IS NULL OR length(payment_ref) NOT BETWEEN 1 AND 256 THEN
                RAISE EXCEPTION 'invalid payment reference' USING ERRCODE = 'P1000';
            END IF;
        ELSIF action_kind = 'transfer' THEN
            SELECT id INTO payer FROM core_billing.ledger_accounts
                WHERE owner_account_id = (action->>'from_account_id')::BIGINT AND bucket = 'wallet';
            SELECT id INTO payee FROM core_billing.ledger_accounts
                WHERE owner_account_id = (action->>'to_account_id')::BIGINT AND bucket = 'wallet';
        ELSIF action_kind = 'claim_affiliate' THEN
            SELECT id INTO payer FROM core_billing.ledger_accounts
                WHERE owner_account_id = (action->>'account_id')::BIGINT AND bucket = 'affiliate';
            SELECT id INTO payee FROM core_billing.ledger_accounts
                WHERE owner_account_id = (action->>'account_id')::BIGINT AND bucket = 'wallet';
        ELSIF action_kind = 'legacy_wallet_reserve' THEN
            -- A scope string alone cannot authorize borrowing. The trusted
            -- charging transaction has frozen the original payer and price,
            -- checked every original-period budget and persisted its verified
            -- provider terminal before requesting exactly this supplement.
            IF op_scope <> 'core-charging' OR current_setting('transaction_isolation') <> 'serializable' THEN
                RAISE EXCEPTION 'legacy supplement requires charging transaction' USING ERRCODE='P1000';
            END IF;
            SELECT supplement.detail INTO legacy_proof
            FROM core_charging.requests r
            JOIN core_charging.usage_events contract ON contract.request_id=r.id AND contract.event_id='reservation-contract:v1'
            JOIN core_charging.usage_events marker ON marker.request_id=r.id AND marker.event_id='reservation-admission:v1'
            JOIN core_charging.usage_events terminal ON terminal.request_id=r.id AND terminal.event_id='model-provider-terminal:v1'
            JOIN core_charging.usage_events supplement ON supplement.request_id=r.id AND supplement.event_id='legacy-wallet-supplement:v1'
            WHERE r.id=action->>'request_id' AND r.payer_account_id=(action->>'account_id')::BIGINT
              AND r.actor_user_id=(p_request->>'actor_user_id')::BIGINT
              AND r.source_subscription_id IS NULL AND r.state IN ('streaming','reconcile')
              AND contract.detail#>>'{legacy_precharge,policy}' IN ('cc52_ordinary_wallet_v1','cc52_tiered_wallet_v1')
              AND marker.detail->>'prepared_sha256'=contract.detail->>'prepared_sha256'
              AND marker.detail->>'admission_spec_sha256'=contract.detail->>'admission_spec_sha256'
              AND marker.detail->>'frozen_price_sha256'=contract.detail->>'frozen_price_sha256'
              AND supplement.detail->>'kind'='legacy_wallet_supplement'
              AND supplement.detail->>'prepared_sha256'=contract.detail->>'prepared_sha256'
              AND supplement.detail->'terminal'=terminal.detail
              AND terminal.detail->>'kind'='model_provider_terminal'
              AND terminal.detail->'normalized_usage'=supplement.detail->'usage'
              AND terminal.detail->>'price_sha256'=contract.detail->>'frozen_price_sha256'
              AND supplement.detail->'price'=r.price
              AND (supplement.detail->>'amount')::BIGINT=r.reserved
              AND (supplement.detail->>'request_revision')::BIGINT=r.revision
              AND (supplement.detail->>'previous_reserved')::BIGINT=(contract.detail#>>'{legacy_precharge,estimated_hold}')::BIGINT
              AND (supplement.detail->>'operator_max_billable')::BIGINT=(contract.detail#>>'{legacy_precharge,operator_max_billable}')::BIGINT
              AND r.reserved<=(contract.detail#>>'{legacy_precharge,operator_max_billable}')::BIGINT
              AND amount=r.reserved-(supplement.detail->>'previous_reserved')::BIGINT
              AND (SELECT coalesce(sum(h.reserved),0) FROM core_charging.ledger_holds h WHERE h.request_id=r.id AND NOT h.closed)
                    =(supplement.detail->>'previous_reserved')::BIGINT
              AND NOT EXISTS (
                  SELECT 1 FROM core_charging.budgets b WHERE
                    ((b.scope='account' AND b.account_id=r.payer_account_id)
                     OR (b.scope='member' AND b.account_id=r.payer_account_id AND b.user_id=r.actor_user_id)
                     OR (b.scope='self' AND b.user_id=r.actor_user_id)
                     OR (b.scope='key' AND b.key_id=r.key_id))
                    AND NOT EXISTS (SELECT 1 FROM core_charging.budget_checks checked
                        WHERE checked.request_id=r.id AND checked.request_revision=r.revision
                          AND checked.budget_id=b.id AND checked.budget_revision=b.revision
                          AND checked.requested_credits=r.reserved
                          AND checked.unlimited=b.unlimited AND checked.limit_credits=b.limit_credits)
              )
            FOR UPDATE OF r;
            IF NOT FOUND THEN
                RAISE EXCEPTION 'legacy supplement lacks frozen authority' USING ERRCODE='P1004';
            END IF;
            SELECT id INTO STRICT legacy_wallet FROM core_billing.ledger_accounts
                WHERE owner_account_id=(action->>'account_id')::BIGINT AND bucket='wallet';
            SELECT id INTO STRICT legacy_reserved FROM core_billing.ledger_accounts
                WHERE owner_account_id=(action->>'account_id')::BIGINT AND bucket='reserved';
            SELECT id INTO STRICT debt_id FROM core_billing.ledger_accounts
                WHERE owner_account_id=(action->>'account_id')::BIGINT AND bucket='debt';
            PERFORM b.ledger_account_id FROM core_billing.balance_state b
                WHERE b.ledger_account_id IN (legacy_wallet,legacy_reserved,debt_id)
                ORDER BY b.ledger_account_id FOR NO KEY UPDATE;
            SELECT least(balance_units,amount) INTO STRICT legacy_cash FROM core_billing.balance_state
                WHERE ledger_account_id=legacy_wallet;
            payer := legacy_wallet; payee := legacy_reserved;
            legs := jsonb_build_array(jsonb_build_object('id',legacy_wallet,'units',-legacy_cash),
                jsonb_build_object('id',debt_id,'units',-(amount-legacy_cash)),
                jsonb_build_object('id',legacy_reserved,'units',amount));
        ELSIF action_kind IN ('charge', 'reserve') THEN
            SELECT id INTO payer FROM core_billing.ledger_accounts
                WHERE owner_account_id = (action->>'account_id')::BIGINT AND bucket = 'wallet';
            IF action_kind = 'charge' THEN payee := revenue;
            ELSE
                SELECT id INTO payee FROM core_billing.ledger_accounts
                    WHERE owner_account_id = (action->>'account_id')::BIGINT AND bucket = 'reserved';
            END IF;
        ELSIF action_kind IN ('capture', 'commerce_capture', 'split_commerce_capture', 'release') THEN
            IF original.kind NOT IN ('reserve','legacy_wallet_reserve') THEN
                RAISE EXCEPTION 'not a reservation' USING ERRCODE = 'P1004';
            END IF;
            IF EXISTS (SELECT 1 FROM core_billing.ledger_journals
                WHERE parent_journal_id = parent_id AND kind IN ('capture', 'commerce_capture', 'split_commerce_capture', 'release')) THEN
                RAISE EXCEPTION 'reservation finalized' USING ERRCODE = 'P1006';
            END IF;
            IF action_kind = 'release' THEN
                payer := original.payee_id; payee := original.payer_id; amount := original.amount_units;
            ELSE
                IF amount > original.amount_units THEN
                    RAISE EXCEPTION 'capture exceeds reservation' USING ERRCODE = 'P1005';
                END IF;
                -- Economic payer stays the ORIGINAL wallet, so refunds never go to a held bucket.
                payer := original.payer_id; payee := revenue; held := original.payee_id;
                IF action_kind = 'split_commerce_capture' THEN
                    -- Only reviewed business leaves construct this closed action.
                    IF op_scope NOT IN ('core-tool-market-credit','core-gitstore') THEN
                        RAISE EXCEPTION 'invalid split capture scope' USING ERRCODE='P1000';
                    END IF;
                    IF op_scope='core-gitstore' AND (
                        original.scope<>'core-gitstore' OR NOT EXISTS (
                            SELECT FROM core_gitstore.orders o
                            WHERE o.reserve_journal_id=parent_id AND o.state='paid'
                              AND o.seller_account_id=(action->>'seller_account_id')::BIGINT
                              AND o.platform_account_id=(action->>'platform_account_id')::BIGINT
                              AND amount=CASE WHEN o.payment_method='balance' THEN o.gross_credits ELSE o.fee_credits END
                              AND (action->>'fee_basis_points')::BIGINT=CASE WHEN o.payment_method='balance' THEN o.fee_basis_points ELSE 10000 END
                              AND original.amount_units=amount
                              AND op_key='settle:'||o.id
                        )
                    ) THEN
                        RAISE EXCEPTION 'Git store capture differs from frozen hold' USING ERRCODE='P1000';
                    END IF;
                    split_bps := (action->>'fee_basis_points')::BIGINT;
                    IF split_bps IS NULL OR split_bps NOT BETWEEN 0 AND 10000 THEN
                        RAISE EXCEPTION 'invalid split capture fee' USING ERRCODE='P1000';
                    END IF;
                    SELECT id INTO payee FROM core_billing.ledger_accounts
                        WHERE owner_account_id=(action->>'seller_account_id')::BIGINT AND bucket='wallet';
                    SELECT id INTO split_platform FROM core_billing.ledger_accounts
                        WHERE owner_account_id=(action->>'platform_account_id')::BIGINT AND bucket='wallet';
                    IF payee IS NULL OR split_platform IS NULL THEN
                        RAISE EXCEPTION 'split capture wallet not found' USING ERRCODE='P1002';
                    END IF;
                    split_fee := floor(amount::NUMERIC*split_bps/10000)::BIGINT;
                    -- Merge shared parties before debt allocation. A seller may
                    -- be the payer or platform; no duplicate entry or debt repay.
                    SELECT jsonb_agg(jsonb_build_object('id',id,'units',units) ORDER BY id) INTO legs
                    FROM (SELECT (v->>'id')::BIGINT AS id,sum((v->>'units')::BIGINT)::BIGINT AS units
                        FROM jsonb_array_elements(jsonb_build_array(
                            jsonb_build_object('id',held,'units',-original.amount_units),
                            jsonb_build_object('id',payee,'units',amount-split_fee),
                            jsonb_build_object('id',split_platform,'units',split_fee),
                            jsonb_build_object('id',payer,'units',original.amount_units-amount))) v
                        GROUP BY (v->>'id')::BIGINT) grouped;
                ELSIF action_kind = 'commerce_capture' THEN
                    SELECT id INTO payee FROM core_billing.ledger_accounts
                        WHERE owner_account_id = (action->>'destination_account_id')::BIGINT AND bucket = 'wallet';
                    IF payee IS NULL OR (payee = payer AND
                        (op_scope <> 'core-commerce' OR original.scope <> 'core-commerce' OR amount <> original.amount_units)) THEN
                        RAISE EXCEPTION 'invalid commerce destination' USING ERRCODE = 'P1000';
                    END IF;
                END IF;
                IF action_kind='commerce_capture' AND payer=payee THEN
                    -- A self-purchase still consumes the full funded reserve.
                    -- Collapse the same wallet's sale and unused-price legs.
                    legs := jsonb_build_array(
                        jsonb_build_object('id',held,'units',-original.amount_units),
                        jsonb_build_object('id',payee,'units',original.amount_units));
                ELSIF action_kind <> 'split_commerce_capture' THEN
                    legs := jsonb_build_array(
                        jsonb_build_object('id', held, 'units', -original.amount_units),
                        jsonb_build_object('id', payee, 'units', amount),
                        jsonb_build_object('id', payer, 'units', original.amount_units - amount));
                END IF;
            END IF;
        ELSE
            IF original.kind NOT IN ('credit', 'transfer', 'charge', 'capture', 'commerce_capture')
                OR (action_kind = 'reverse' AND original.kind IN ('capture', 'commerce_capture')) THEN
                RAISE EXCEPTION 'original cannot be compensated this way' USING ERRCODE = 'P1004';
            END IF;
            -- Restoring debt repaid by an incoming payment requires the original
            -- provider/refund basis. Fail visibly until that bridge is supplied;
            -- never replace a debt repayment with newly spendable wallet funds.
            IF action_kind NOT IN ('refund_topup','refund_commerce') AND original.kind IN ('credit', 'transfer', 'commerce_capture') AND EXISTS (
                SELECT 1 FROM core_billing.ledger_entries e JOIN core_billing.ledger_accounts a
                    ON a.id=e.ledger_account_id WHERE e.journal_id=original.id
                    AND a.bucket='debt' AND e.delta_units>0
            ) THEN RAISE EXCEPTION 'debt repayment refund requires original basis' USING ERRCODE = 'P1004'; END IF;
            SELECT COALESCE(sum(amount_units), 0) INTO refunded FROM core_billing.ledger_journals
                WHERE parent_journal_id = parent_id AND kind IN ('refund', 'refund_topup', 'refund_commerce', 'reverse');
            IF action_kind IN ('reverse','refund_commerce') THEN
                IF action_kind = 'refund_commerce' AND original.kind <> 'commerce_capture' THEN
                    RAISE EXCEPTION 'not a commerce capture' USING ERRCODE='P1004';
                END IF;
                IF refunded <> 0 THEN RAISE EXCEPTION 'already compensated' USING ERRCODE = 'P1007'; END IF;
                amount := original.amount_units;
            END IF;
            IF amount > original.amount_units - refunded THEN
                RAISE EXCEPTION 'refund exceeds remaining amount' USING ERRCODE = 'P1005';
            END IF;
            payer := original.payee_id; payee := original.payer_id;
            IF action_kind='refund_commerce' AND payer=payee THEN
                IF op_scope <> 'core-commerce' OR original.scope <> 'core-commerce' THEN
                    RAISE EXCEPTION 'invalid self commerce refund' USING ERRCODE='P1000';
                END IF;
                -- Buyer and seller are the same economic wallet. The full
                -- capture already returned its reserve (including debt repayment).
                -- Compensation records the original amount once, without a
                -- second credit, debit, debt change or balance revision.
                legs := '[]'::JSONB;
            ELSIF action_kind IN ('refund_topup','refund_commerce') THEN
                IF action_kind = 'refund_topup' THEN
                    refund_ref := action->>'refund_reference';
                    IF original.kind <> 'credit' OR refund_ref IS NULL OR length(refund_ref) NOT BETWEEN 1 AND 256 THEN
                        RAISE EXCEPTION 'invalid verified topup refund' USING ERRCODE='P1000';
                    END IF;
                END IF;
                refund_wallet := original.payee_id;
                SELECT d.id INTO STRICT refund_debt FROM core_billing.ledger_accounts w
                    JOIN core_billing.ledger_accounts d ON d.owner_account_id=w.owner_account_id AND d.bucket='debt'
                    WHERE w.id=refund_wallet AND w.bucket='wallet';
                SELECT d.id INTO refund_recipient_debt FROM core_billing.ledger_accounts w
                    JOIN core_billing.ledger_accounts d ON d.owner_account_id=w.owner_account_id AND d.bucket='debt'
                    WHERE w.id=payee AND w.bucket='wallet';
                -- Lock these in the same order as every other ledger posting.
                PERFORM b.ledger_account_id FROM core_billing.balance_state b
                    WHERE b.ledger_account_id IN (refund_wallet,refund_debt,payee,refund_recipient_debt)
                    ORDER BY b.ledger_account_id FOR NO KEY UPDATE;
                SELECT least(balance_units,amount) INTO STRICT refund_wallet_units
                    FROM core_billing.balance_state WHERE ledger_account_id=refund_wallet;
                IF action_kind = 'refund_commerce' THEN
                    SELECT COALESCE(sum(delta_units),0) INTO original_debt_repayment
                        FROM core_billing.ledger_entries WHERE journal_id=parent_id
                            AND ledger_account_id=refund_debt AND delta_units>0;
                    IF amount-refund_wallet_units > original_debt_repayment THEN
                        RAISE EXCEPTION 'spent seller funds are not new debt' USING ERRCODE='P1003';
                    END IF;
                END IF;
                legs := jsonb_build_array(jsonb_build_object('id',refund_wallet,'units',-refund_wallet_units),
                    jsonb_build_object('id',refund_debt,'units',-(amount-refund_wallet_units)),
                    jsonb_build_object('id',payee,'units',amount));
            END IF;
        END IF;
        IF payer IS NULL OR payee IS NULL THEN
            RAISE EXCEPTION 'wallet not found' USING ERRCODE = 'P1002';
        END IF;
        IF payer = payee AND action_kind <> 'split_commerce_capture'
            AND NOT (op_scope='core-commerce' AND action_kind IN ('commerce_capture','refund_commerce')) THEN
            RAISE EXCEPTION 'self transfer' USING ERRCODE = 'P1000';
        END IF;
        IF legs IS NULL THEN
            legs := jsonb_build_array(jsonb_build_object('id', payer, 'units', -amount),
                jsonb_build_object('id', payee, 'units', amount));
        END IF;

        -- Lock incoming wallets AND their debt buckets before choosing the
        -- repayment split. Every writer uses the same ascending balance order.
        PERFORM b.ledger_account_id FROM core_billing.balance_state b
            WHERE b.ledger_account_id IN (SELECT (value->>'id')::BIGINT FROM jsonb_array_elements(legs)
                UNION SELECT d.id FROM jsonb_array_elements(legs) l
                    JOIN core_billing.ledger_accounts w ON w.id=(l.value->>'id')::BIGINT
                    JOIN core_billing.ledger_accounts d ON d.owner_account_id=w.owner_account_id AND d.bucket='debt'
                    WHERE w.bucket='wallet' AND (l.value->>'units')::BIGINT>0)
            ORDER BY b.ledger_account_id FOR NO KEY UPDATE;
        adjusted_legs := '[]'::JSONB;
        FOR leg IN SELECT value FROM jsonb_array_elements(legs) LOOP
            debt_id := NULL;
            IF (leg->>'units')::BIGINT>0 THEN
                SELECT d.id,b.balance_units INTO debt_id,debt_balance FROM core_billing.ledger_accounts w
                    JOIN core_billing.ledger_accounts d ON d.owner_account_id=w.owner_account_id AND d.bucket='debt'
                    JOIN core_billing.balance_state b ON b.ledger_account_id=d.id
                    WHERE w.id=(leg->>'id')::BIGINT AND w.bucket='wallet';
            END IF;
            IF debt_id IS NOT NULL AND debt_balance<0 THEN
                repayment := least((leg->>'units')::BIGINT, -debt_balance);
                adjusted_legs := adjusted_legs || jsonb_build_array(jsonb_build_object('id',debt_id,'units',repayment));
                leg := jsonb_set(leg,'{units}',to_jsonb((leg->>'units')::BIGINT-repayment));
            END IF;
            adjusted_legs := adjusted_legs || jsonb_build_array(leg);
        END LOOP;
        legs := adjusted_legs;
        INSERT INTO core_billing.ledger_journals(scope, operation_key, kind, payer_id, payee_id,
            amount_units, parent_journal_id, payment_reference, refund_reference, actor_user_id, reason)
            VALUES (op_scope, op_key, action_kind, payer, payee, amount, parent_id, payment_ref, refund_ref,
                (p_request->>'actor_user_id')::BIGINT, p_request->>'reason') RETURNING id INTO posted_id;
        FOR leg IN SELECT value FROM jsonb_array_elements(legs)
            WHERE (value->>'units')::BIGINT <> 0 ORDER BY (value->>'id')::BIGINT
        LOOP
            INSERT INTO core_billing.ledger_entries(journal_id, ledger_account_id, delta_units)
                VALUES (posted_id, (leg->>'id')::BIGINT, (leg->>'units')::BIGINT);
        END LOOP;
        SELECT jsonb_build_object('status', 'posted', 'journal_id', posted_id, 'entries',
            COALESCE(jsonb_agg(jsonb_build_object('ledger_account_id', e.ledger_account_id, 'delta_units', e.delta_units,
                'balance_after_units', e.balance_after_units, 'balance_revision', e.balance_revision)
                ORDER BY e.ledger_account_id),'[]'::JSONB)) INTO result
            FROM core_billing.ledger_entries e WHERE e.journal_id = posted_id;
    EXCEPTION
        WHEN SQLSTATE 'P1002' OR SQLSTATE 'P1003' OR SQLSTATE 'P1004'
            OR SQLSTATE 'P1005' OR SQLSTATE 'P1006' OR SQLSTATE 'P1007' THEN
            GET STACKED DIAGNOSTICS err = RETURNED_SQLSTATE;
            result := jsonb_build_object('status', 'rejected', 'code', CASE err
                WHEN 'P1002' THEN 'not_found' WHEN 'P1003' THEN 'insufficient_funds'
                WHEN 'P1004' THEN 'invalid_original' WHEN 'P1005' THEN 'exceeds_remaining'
                WHEN 'P1006' THEN 'already_finalized' WHEN 'P1007' THEN 'already_compensated' END);
        WHEN numeric_value_out_of_range THEN
            result := jsonb_build_object('status', 'rejected', 'code', 'amount_overflow');
        WHEN unique_violation THEN
            GET STACKED DIAGNOSTICS violated = CONSTRAINT_NAME;
            IF violated NOT IN ('ledger_payment_once','ledger_refund_once') THEN RAISE; END IF;
            result := jsonb_build_object('status', 'rejected', 'code', CASE violated
                WHEN 'ledger_refund_once' THEN 'duplicate_refund' ELSE 'duplicate_payment' END);
    END;
    INSERT INTO core_billing.ledger_operations(scope, operation_key, request, result)
        VALUES (op_scope, op_key, p_request, result);
    RETURN result;
EXCEPTION WHEN unique_violation THEN
    GET STACKED DIAGNOSTICS violated = CONSTRAINT_NAME;
    -- An advisory-lock wait does not refresh a SERIALIZABLE snapshot. If the
    -- permanent operation receipt was committed after that snapshot, its two
    -- identity constraints can conflict before SSI reports 40001. Retry the
    -- whole transaction so the normal replay/payload check sees the receipt.
    -- Payment, reservation-terminal and every other uniqueness error retain
    -- their existing business/error semantics.
    IF current_setting('transaction_isolation') = 'serializable'
        AND violated IN ('ledger_operations_pkey', 'ledger_journals_scope_operation_key_key') THEN
        RAISE EXCEPTION 'retry complete ledger transaction' USING ERRCODE = '40001';
    END IF;
    RAISE;
END $$;

-- Owner-only receipt for the exact Core92 -> Core93 offline upgrade.
CREATE TABLE core_meta.git_store_upgrades (
    upgrade_id TEXT PRIMARY KEY,
    request_sha256 BYTEA NOT NULL CHECK(octet_length(request_sha256)=32),
    request JSONB NOT NULL CHECK(jsonb_typeof(request)='object'),
    preserved_data_sha256 BYTEA NOT NULL CHECK(octet_length(preserved_data_sha256)=32),
    preserved_permissions_sha256 BYTEA NOT NULL CHECK(octet_length(preserved_permissions_sha256)=32),
    successor_catalog_sha256 BYTEA NOT NULL CHECK(octet_length(successor_catalog_sha256)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER git_store_upgrades_immutable BEFORE UPDATE OR DELETE ON core_meta.git_store_upgrades
    FOR EACH ROW EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER git_store_upgrades_no_truncate BEFORE TRUNCATE ON core_meta.git_store_upgrades
    FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
REVOKE ALL ON core_meta.git_store_upgrades FROM PUBLIC;
