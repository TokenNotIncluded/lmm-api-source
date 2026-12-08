-- Additive Core93 -> Core94. Sales proceeds are consumption-only credits.
-- Existing balances and immutable journals are not reclassified or rewritten.
-- New buckets are opened lazily by the same controlled wallet/ledger functions.
ALTER TABLE core_billing.ledger_accounts DROP CONSTRAINT ledger_accounts_bucket_check;
ALTER TABLE core_billing.ledger_accounts ADD CONSTRAINT ledger_accounts_bucket_check
    CHECK (bucket IN ('wallet','reserved','debt','affiliate','clearing','revenue','sales_credit','sales_reserved'));
ALTER TABLE core_billing.ledger_accounts DROP CONSTRAINT ledger_accounts_check;
ALTER TABLE core_billing.ledger_accounts ADD CONSTRAINT ledger_accounts_check
    CHECK ((owner_account_id IS NOT NULL) =
        (bucket IN ('wallet','reserved','debt','affiliate','sales_credit','sales_reserved')));

CREATE OR REPLACE FUNCTION core_billing.open_ledger_wallet(p_account_id BIGINT) RETURNS JSONB
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE wallet_id BIGINT; reserved_id BIGINT;
BEGIN
    IF p_account_id IS NULL OR p_account_id <= 0 OR NOT EXISTS (
        SELECT 1 FROM core_identity.accounts WHERE id = p_account_id
    ) THEN
        RAISE EXCEPTION 'account not found' USING ERRCODE = 'P1002';
    END IF;
    -- All callers create these buckets in the same order. This never credits them.
    INSERT INTO core_billing.ledger_accounts(owner_account_id, bucket) VALUES (p_account_id, 'wallet')
        ON CONFLICT (owner_account_id, bucket) DO NOTHING;
    INSERT INTO core_billing.ledger_accounts(owner_account_id, bucket) VALUES (p_account_id, 'reserved')
        ON CONFLICT (owner_account_id, bucket) DO NOTHING;
    INSERT INTO core_billing.ledger_accounts(owner_account_id, bucket) VALUES (p_account_id, 'debt')
        ON CONFLICT (owner_account_id, bucket) DO NOTHING;
    INSERT INTO core_billing.ledger_accounts(owner_account_id, bucket) VALUES (p_account_id, 'affiliate')
        ON CONFLICT (owner_account_id, bucket) DO NOTHING;
    INSERT INTO core_billing.ledger_accounts(owner_account_id, bucket) VALUES (p_account_id, 'sales_credit')
        ON CONFLICT (owner_account_id, bucket) DO NOTHING;
    INSERT INTO core_billing.ledger_accounts(owner_account_id, bucket) VALUES (p_account_id, 'sales_reserved')
        ON CONFLICT (owner_account_id, bucket) DO NOTHING;
    SELECT id INTO STRICT wallet_id FROM core_billing.ledger_accounts
        WHERE owner_account_id = p_account_id AND bucket = 'wallet';
    SELECT id INTO STRICT reserved_id FROM core_billing.ledger_accounts
        WHERE owner_account_id = p_account_id AND bucket = 'reserved';
    RETURN jsonb_build_object('account_id', p_account_id, 'wallet_id', wallet_id, 'reserved_id', reserved_id);
END $$;

CREATE OR REPLACE FUNCTION core_billing.ledger_apply_entry() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
DECLARE old_units BIGINT; old_revision BIGINT; account_bucket TEXT; journal_kind TEXT;
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM core_billing.ledger_journals j
        WHERE j.id = NEW.journal_id AND j.created_xid = pg_current_xact_id()
          AND NOT EXISTS (SELECT 1 FROM core_billing.ledger_operations o
              WHERE o.scope = j.scope AND o.operation_key = j.operation_key)
    ) THEN
        RAISE EXCEPTION 'journal is already sealed' USING ERRCODE = '55000';
    END IF;
    SELECT b.balance_units, b.revision, a.bucket INTO STRICT old_units, old_revision, account_bucket
        FROM core_billing.balance_state b JOIN core_billing.ledger_accounts a ON a.id = b.ledger_account_id
        WHERE b.ledger_account_id = NEW.ledger_account_id FOR NO KEY UPDATE OF b;
    NEW.balance_after_units := old_units + NEW.delta_units;
    NEW.balance_revision := old_revision + 1;
    SELECT kind INTO STRICT journal_kind FROM core_billing.ledger_journals WHERE id = NEW.journal_id;
    IF (account_bucket IN ('wallet', 'reserved', 'revenue', 'sales_credit', 'sales_reserved') AND NEW.balance_after_units < 0)
        OR (account_bucket = 'debt' AND NEW.balance_after_units > 0)
        OR (account_bucket = 'debt' AND NEW.balance_after_units < old_units AND journal_kind NOT IN ('opening','refund_topup','refund_commerce','legacy_wallet_reserve'))
        OR (account_bucket = 'affiliate' AND NEW.balance_after_units < 0
            AND journal_kind NOT IN ('opening','affiliate_clawback') AND NEW.balance_after_units < old_units) THEN
        RAISE EXCEPTION 'insufficient funds' USING ERRCODE = 'P1003';
    END IF;
    UPDATE core_billing.balance_state SET balance_units = NEW.balance_after_units, revision = NEW.balance_revision
        WHERE ledger_account_id = NEW.ledger_account_id;
    RETURN NEW;
END $$;


-- Private leg routing, called only inside the controlled posting transaction
-- after all participating balances have been locked in ascending account order.
-- The immutable reserve/capture entries carry the funding source; no mutable
-- "remaining sales income" counter and no caller-controlled source flag exist.
CREATE FUNCTION core_billing.git_store_sales_credit_route(
    p_request JSONB, p_parent_id BIGINT, p_legs JSONB
) RETURNS JSONB
LANGUAGE plpgsql SET search_path=pg_catalog AS $$
DECLARE
    scope_name TEXT := p_request->>'scope';
    action JSONB := p_request->'action';
    kind_name TEXT := action->>'kind';
    allowed_consumer BOOLEAN := scope_name IN (
        'core-charging','core-subscription-wallet','core-gitstore',
        'core-commerce','core-tool-market','core-tool-market-credit','core-bounty');
    original core_billing.ledger_journals%ROWTYPE;
    legs JSONB := p_legs;
    extra JSONB := '[]'::JSONB;
    amount BIGINT; used_sales BIGINT := 0; held_sales BIGINT := 0;
    returned_sales BIGINT := 0; restored_sales BIGINT := 0;
    previously_refunded BIGINT := 0; original_sales BIGINT := 0;
    payer_owner BIGINT; payer_wallet BIGINT; payer_sales BIGINT; payer_sales_held BIGINT;
    recipient_owner BIGINT; recipient_wallet BIGINT; recipient_sales BIGINT;
    platform_wallet BIGINT; platform_sales BIGINT;
    seller_restricted BIGINT; fee_restricted BIGINT; fee BIGINT;
    cash BIGINT; cash_target BIGINT; debt_id BIGINT; debt_repaid BIGINT;
BEGIN
    IF kind_name IN ('charge','reserve','legacy_wallet_reserve') AND allowed_consumer THEN
        amount := (action->>'amount_units')::BIGINT;
        payer_owner := (action->>'account_id')::BIGINT;
        SELECT id INTO STRICT payer_wallet FROM core_billing.ledger_accounts
            WHERE owner_account_id=payer_owner AND bucket='wallet';
        SELECT a.id,b.balance_units INTO STRICT payer_sales,cash
            FROM core_billing.ledger_accounts a JOIN core_billing.balance_state b ON b.ledger_account_id=a.id
            WHERE a.owner_account_id=payer_owner AND a.bucket='sales_credit';
        used_sales := least(cash,amount);
        IF kind_name='legacy_wallet_reserve' THEN
            -- The parent function already checked the original request, provider
            -- proof and borrowing limit. Sales credit is consumed before cash;
            -- only the remaining authorized shortfall becomes legacy debt.
            SELECT least(balance_units,amount-used_sales) INTO STRICT cash
                FROM core_billing.balance_state WHERE ledger_account_id=payer_wallet;
            SELECT id INTO STRICT debt_id FROM core_billing.ledger_accounts
                WHERE owner_account_id=payer_owner AND bucket='debt';
            SELECT id INTO STRICT payer_sales_held FROM core_billing.ledger_accounts
                WHERE owner_account_id=payer_owner AND bucket='sales_reserved';
            SELECT id INTO STRICT recipient_wallet FROM core_billing.ledger_accounts
                WHERE owner_account_id=payer_owner AND bucket='reserved';
            legs := jsonb_build_array(
                jsonb_build_object('id',payer_wallet,'units',-cash),
                jsonb_build_object('id',payer_sales,'units',-used_sales),
                jsonb_build_object('id',debt_id,'units',-(amount-used_sales-cash)),
                jsonb_build_object('id',recipient_wallet,'units',amount-used_sales),
                jsonb_build_object('id',payer_sales_held,'units',used_sales));
        ELSIF used_sales>0 THEN
            extra := extra || jsonb_build_array(
                jsonb_build_object('id',payer_wallet,'units',used_sales),
                jsonb_build_object('id',payer_sales,'units',-used_sales));
            IF kind_name='reserve' THEN
                SELECT id INTO STRICT recipient_wallet FROM core_billing.ledger_accounts
                    WHERE owner_account_id=payer_owner AND bucket='reserved';
                SELECT id INTO STRICT payer_sales_held FROM core_billing.ledger_accounts
                    WHERE owner_account_id=payer_owner AND bucket='sales_reserved';
                extra := extra || jsonb_build_array(
                    jsonb_build_object('id',recipient_wallet,'units',-used_sales),
                    jsonb_build_object('id',payer_sales_held,'units',used_sales));
            END IF;
        END IF;
    ELSIF kind_name IN ('capture','commerce_capture','split_commerce_capture','release') THEN
        SELECT * INTO STRICT original FROM core_billing.ledger_journals WHERE id=p_parent_id;
        SELECT owner_account_id INTO STRICT payer_owner FROM core_billing.ledger_accounts
            WHERE id=original.payer_id;
        SELECT id INTO STRICT payer_sales FROM core_billing.ledger_accounts
            WHERE owner_account_id=payer_owner AND bucket='sales_credit';
        SELECT id INTO STRICT payer_sales_held FROM core_billing.ledger_accounts
            WHERE owner_account_id=payer_owner AND bucket='sales_reserved';
        SELECT coalesce(sum(e.delta_units),0)::BIGINT INTO held_sales
            FROM core_billing.ledger_entries e WHERE e.journal_id=original.id
                AND e.ledger_account_id=payer_sales_held AND e.delta_units>0;
        IF kind_name='release' THEN
            extra := extra || jsonb_build_array(
                jsonb_build_object('id',original.payee_id,'units',held_sales),
                jsonb_build_object('id',payer_sales_held,'units',-held_sales),
                jsonb_build_object('id',original.payer_id,'units',-held_sales),
                jsonb_build_object('id',payer_sales,'units',held_sales));
        ELSE
            amount := (action->>'amount_units')::BIGINT;
            used_sales := least(held_sales,amount);
            IF used_sales>0 AND NOT allowed_consumer THEN
                RAISE EXCEPTION 'sales income is restricted to consumption' USING ERRCODE='P1004';
            END IF;
            returned_sales := held_sales-used_sales;
            extra := extra || jsonb_build_array(
                jsonb_build_object('id',original.payee_id,'units',held_sales),
                jsonb_build_object('id',payer_sales_held,'units',-held_sales),
                jsonb_build_object('id',original.payer_id,'units',-returned_sales),
                jsonb_build_object('id',payer_sales,'units',returned_sales));
            IF kind_name='commerce_capture' AND used_sales>0 THEN
                recipient_owner := (action->>'destination_account_id')::BIGINT;
                SELECT id INTO STRICT recipient_wallet FROM core_billing.ledger_accounts
                    WHERE owner_account_id=recipient_owner AND bucket='wallet';
                SELECT id INTO STRICT recipient_sales FROM core_billing.ledger_accounts
                    WHERE owner_account_id=recipient_owner AND bucket='sales_credit';
                extra := extra || jsonb_build_array(
                    jsonb_build_object('id',recipient_wallet,'units',-used_sales),
                    jsonb_build_object('id',recipient_sales,'units',used_sales));
            ELSIF kind_name='split_commerce_capture' THEN
                fee := floor(amount::NUMERIC*(action->>'fee_basis_points')::BIGINT/10000)::BIGINT;
                fee_restricted := least(used_sales,fee);
                seller_restricted := CASE WHEN scope_name='core-gitstore' THEN amount-fee
                    ELSE used_sales-fee_restricted END;
                SELECT id INTO STRICT recipient_wallet FROM core_billing.ledger_accounts
                    WHERE owner_account_id=(action->>'seller_account_id')::BIGINT AND bucket='wallet';
                SELECT id INTO STRICT recipient_sales FROM core_billing.ledger_accounts
                    WHERE owner_account_id=(action->>'seller_account_id')::BIGINT AND bucket='sales_credit';
                SELECT id INTO STRICT platform_wallet FROM core_billing.ledger_accounts
                    WHERE owner_account_id=(action->>'platform_account_id')::BIGINT AND bucket='wallet';
                SELECT id INTO STRICT platform_sales FROM core_billing.ledger_accounts
                    WHERE owner_account_id=(action->>'platform_account_id')::BIGINT AND bucket='sales_credit';
                -- Even a shared payer/seller/platform account cannot turn
                -- restricted credit into cash through the fee leg.
                extra := extra || jsonb_build_array(
                    jsonb_build_object('id',recipient_wallet,'units',-seller_restricted),
                    jsonb_build_object('id',recipient_sales,'units',seller_restricted),
                    jsonb_build_object('id',platform_wallet,'units',-fee_restricted),
                    jsonb_build_object('id',platform_sales,'units',fee_restricted));
            END IF;
        END IF;
    ELSIF kind_name IN ('refund','refund_commerce','reverse') THEN
        SELECT * INTO STRICT original FROM core_billing.ledger_journals WHERE id=p_parent_id;
        IF original.kind IN ('charge','capture','commerce_capture') THEN
            -- Exact self-commerce compensation was already represented by a
            -- no-op receipt in Core93; its reserve was returned on capture.
            IF kind_name='refund_commerce' AND original.payer_id=original.payee_id THEN
                RETURN p_legs;
            END IF;
            SELECT owner_account_id INTO STRICT payer_owner FROM core_billing.ledger_accounts
                WHERE id=original.payer_id;
            SELECT id INTO STRICT payer_sales FROM core_billing.ledger_accounts
                WHERE owner_account_id=payer_owner AND bucket='sales_credit';
            IF original.kind='charge' THEN
                SELECT coalesce(-sum(e.delta_units),0)::BIGINT INTO original_sales
                    FROM core_billing.ledger_entries e WHERE e.journal_id=original.id
                        AND e.ledger_account_id=payer_sales AND e.delta_units<0;
            ELSE
                -- A Commerce capture may follow earlier partial hold refunds.
                -- Read what this capture actually consumed, excluding unused
                -- sales credit returned to its payer by a partial capture.
                SELECT (
                    coalesce(-sum(e.delta_units) FILTER(WHERE a.bucket='sales_reserved' AND e.delta_units<0),0)
                    -coalesce(sum(e.delta_units) FILTER(WHERE a.bucket='sales_credit' AND e.delta_units>0),0)
                )::BIGINT INTO original_sales
                    FROM core_billing.ledger_entries e JOIN core_billing.ledger_accounts a ON a.id=e.ledger_account_id
                    WHERE e.journal_id=original.id AND a.owner_account_id=payer_owner;
                IF original_sales<0 OR original_sales>original.amount_units THEN
                    RAISE EXCEPTION 'capture funding source differs from its amount' USING ERRCODE='P1004';
                END IF;
            END IF;
            amount := CASE WHEN kind_name IN ('reverse','refund_commerce') THEN original.amount_units
                ELSE (action->>'amount_units')::BIGINT END;
            SELECT coalesce(sum(amount_units),0)::BIGINT INTO previously_refunded
                FROM core_billing.ledger_journals WHERE parent_journal_id=original.id
                    AND kind IN ('refund','refund_topup','refund_commerce','reverse');
            -- Repeated partial refunds restore the frozen sales portion first,
            -- at most once in total, independent of the current wallet balance.
            restored_sales := least(original_sales,previously_refunded+amount)
                -least(original_sales,previously_refunded);
            IF original.kind='commerce_capture' AND restored_sales>0 THEN
                recipient_wallet := original.payee_id;
                SELECT owner_account_id INTO STRICT recipient_owner FROM core_billing.ledger_accounts
                    WHERE id=recipient_wallet;
                SELECT id INTO STRICT recipient_sales FROM core_billing.ledger_accounts
                    WHERE owner_account_id=recipient_owner AND bucket='sales_credit';
                IF kind_name='refund_commerce' THEN
                    cash_target := amount-restored_sales;
                    SELECT least(balance_units,cash_target) INTO STRICT cash
                        FROM core_billing.balance_state WHERE ledger_account_id=recipient_wallet;
                    SELECT id INTO STRICT debt_id FROM core_billing.ledger_accounts
                        WHERE owner_account_id=recipient_owner AND bucket='debt';
                    SELECT coalesce(sum(delta_units),0)::BIGINT INTO debt_repaid
                        FROM core_billing.ledger_entries WHERE journal_id=original.id
                            AND ledger_account_id=debt_id AND delta_units>0;
                    IF cash_target-cash>debt_repaid THEN
                        RAISE EXCEPTION 'spent seller funds are not new debt' USING ERRCODE='P1003';
                    END IF;
                    legs := jsonb_build_array(
                        jsonb_build_object('id',recipient_wallet,'units',-cash),
                        jsonb_build_object('id',recipient_sales,'units',-restored_sales),
                        jsonb_build_object('id',debt_id,'units',-(cash_target-cash)),
                        jsonb_build_object('id',original.payer_id,'units',amount));
                ELSE
                    extra := extra || jsonb_build_array(
                        jsonb_build_object('id',recipient_wallet,'units',restored_sales),
                        jsonb_build_object('id',recipient_sales,'units',-restored_sales));
                END IF;
            END IF;
            extra := extra || jsonb_build_array(
                jsonb_build_object('id',original.payer_id,'units',-restored_sales),
                jsonb_build_object('id',payer_sales,'units',restored_sales));
        END IF;
    END IF;
    SELECT coalesce(jsonb_agg(jsonb_build_object('id',id,'units',units) ORDER BY id),'[]'::JSONB) INTO legs
    FROM (
        SELECT (value->>'id')::BIGINT AS id,sum((value->>'units')::BIGINT)::BIGINT AS units
        FROM jsonb_array_elements(legs||extra) GROUP BY (value->>'id')::BIGINT
    ) grouped WHERE units<>0;
    RETURN legs;
END $$;
REVOKE ALL ON FUNCTION core_billing.git_store_sales_credit_route(JSONB,BIGINT,JSONB) FROM PUBLIC;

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
    participating_owners BIGINT[]; participating_owner BIGINT;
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

        -- Open missing source buckets and lock every participating account's
        -- balances before any amount-dependent split. This includes ordinary
        -- cash, sales credit, both holds and debt, always in the same ID order.
        SELECT array_agg(owner_id ORDER BY owner_id) INTO participating_owners
        FROM (
            SELECT DISTINCT owner_id FROM (
                VALUES ((action->>'account_id')::BIGINT),
                    ((action->>'from_account_id')::BIGINT),
                    ((action->>'to_account_id')::BIGINT),
                    ((action->>'destination_account_id')::BIGINT),
                    ((action->>'seller_account_id')::BIGINT),
                    ((action->>'platform_account_id')::BIGINT),
                    ((SELECT owner_account_id FROM core_billing.ledger_accounts WHERE id=original.payer_id)),
                    ((SELECT owner_account_id FROM core_billing.ledger_accounts WHERE id=original.payee_id))
            ) participants(owner_id) WHERE owner_id IS NOT NULL
        ) owners;
        FOREACH participating_owner IN ARRAY coalesce(participating_owners,ARRAY[]::BIGINT[]) LOOP
            PERFORM core_billing.open_ledger_wallet(participating_owner);
        END LOOP;
        PERFORM b.ledger_account_id FROM core_billing.balance_state b
            JOIN core_billing.ledger_accounts a ON a.id=b.ledger_account_id
            WHERE a.owner_account_id=ANY(coalesce(participating_owners,ARRAY[]::BIGINT[]))
                OR a.id IN (original.payer_id,original.payee_id)
                OR (action_kind IN ('gift','credit') AND a.id=clearing)
                OR (action_kind IN ('charge','capture') AND a.id=revenue)
            ORDER BY b.ledger_account_id FOR NO KEY UPDATE OF b;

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
            ELSIF action_kind IN ('refund_topup','refund_commerce')
                AND NOT (action_kind='refund_commerce' AND EXISTS (
                    SELECT FROM core_billing.ledger_entries e JOIN core_billing.ledger_accounts a ON a.id=e.ledger_account_id
                    WHERE e.journal_id=original.id AND a.bucket='sales_credit' AND e.delta_units>0
                )) THEN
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

        -- Re-route only reviewed consumption and its original compensation.
        -- Transfers and external topup refunds retain ordinary-cash semantics.
        legs := core_billing.git_store_sales_credit_route(p_request,parent_id,legs);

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
        -- Public balances use signed BIGINT units. Adding a second spendable
        -- or held bucket must not make an otherwise posted balance unreadable.
        IF EXISTS (
            SELECT a.owner_account_id
            FROM core_billing.ledger_accounts a
            JOIN core_billing.balance_state b ON b.ledger_account_id=a.id
            LEFT JOIN (
                SELECT (value->>'id')::BIGINT AS id,(value->>'units')::NUMERIC AS delta
                FROM jsonb_array_elements(legs)
            ) changes ON changes.id=a.id
            WHERE a.owner_account_id=ANY(coalesce(participating_owners,ARRAY[]::BIGINT[]))
            GROUP BY a.owner_account_id
            HAVING sum(b.balance_units::NUMERIC+coalesce(changes.delta,0))
                FILTER(WHERE a.bucket IN ('wallet','sales_credit'))>9223372036854775807::NUMERIC
                OR sum(b.balance_units::NUMERIC+coalesce(changes.delta,0))
                FILTER(WHERE a.bucket IN ('reserved','sales_reserved'))>9223372036854775807::NUMERIC
        ) THEN
            RAISE EXCEPTION 'aggregate wallet amount overflow' USING ERRCODE='22003';
        END IF;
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

-- Core94 override of the existing STORE02 posting port.
-- Retain the original order authority, idempotency and cumulative ceilings.
-- Sales-credit sources are reconstructed from immutable funding entries.
CREATE OR REPLACE FUNCTION core_commerce.post_refund_delta(
    original_order BIGINT, p_operation_key TEXT, frozen_request JSONB,
    actor_id BIGINT, units BIGINT, capture_remaining BOOLEAN
) RETURNS BIGINT LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog AS $$
DECLARE
    o core_commerce.orders%ROWTYPE;
    reservation core_billing.ledger_journals%ROWTYPE;
    captured core_billing.ledger_journals%ROWTYPE;
    previous core_billing.ledger_operations%ROWTYPE;
    returned BIGINT; journal BIGINT; parent BIGINT; payer BIGINT; payee BIGINT;
    source_wallet BIGINT; source_debt BIGINT;
    recipient_debt BIGINT; recipient_debt_balance BIGINT;
    restored NUMERIC; original_repayment BIGINT; debit_wallet BIGINT; debit_debt BIGINT;
    incoming_debt BIGINT; incoming_wallet BIGINT;
    buyer_sales BIGINT; buyer_sales_held BIGINT; seller_sales BIGINT;
    source_sales BIGINT; recipient_sales BIGINT;
    reserved_sales BIGINT; captured_sales BIGINT; refunded_after_capture BIGINT;
    sales_units BIGINT; ordinary_units BIGINT; participant BIGINT;
    journal_kind TEXT; legs JSONB; leg RECORD;
BEGIN
    IF p_operation_key IS NULL OR p_operation_key !~ '^[a-f0-9]{64}$' OR actor_id IS NULL OR actor_id<=0 OR units IS NULL OR units<=0 OR frozen_request IS NULL OR capture_remaining IS NULL THEN
        RAISE EXCEPTION 'invalid original-order money operation' USING ERRCODE='P1000';
    END IF;
    SELECT * INTO STRICT o FROM core_commerce.orders WHERE id=original_order FOR UPDATE;
    SELECT * INTO STRICT reservation FROM core_billing.ledger_journals WHERE id=o.reserve_journal_id FOR NO KEY UPDATE;
    IF reservation.kind<>'reserve' OR reservation.scope<>'core-commerce' OR reservation.amount_units<>o.credits THEN
        RAISE EXCEPTION 'original reservation changed' USING ERRCODE='P1004';
    END IF;
    INSERT INTO core_commerce.refund_totals(order_id) VALUES(o.id) ON CONFLICT DO NOTHING;
    SELECT refunded_units INTO returned FROM core_commerce.refund_totals WHERE order_id=o.id FOR UPDATE;
    SELECT * INTO previous FROM core_billing.ledger_operations
        WHERE scope='core-commerce' AND ledger_operations.operation_key=p_operation_key;
    IF FOUND THEN
        IF previous.request IS DISTINCT FROM frozen_request THEN
            RAISE EXCEPTION 'original operation changed' USING ERRCODE='P1001';
        END IF;
        IF previous.result->>'status'<>'posted' THEN
            RAISE EXCEPTION 'original operation has no successful receipt' USING ERRCODE='P1004';
        END IF;
        RETURN (previous.result->>'journal_id')::BIGINT;
    END IF;
    IF units>o.credits-returned THEN
        RAISE EXCEPTION 'cumulative refund exceeds original principal' USING ERRCODE='P1005';
    END IF;

    -- Lock the immutable capture before balances, matching post_ledger's order.
    -- A settled self-sale refund remains a zero-movement Core receipt.
    IF NOT capture_remaining AND o.state='settled' AND o.settlement_journal_id IS NOT NULL THEN
        SELECT * INTO STRICT captured FROM core_billing.ledger_journals WHERE id=o.settlement_journal_id FOR NO KEY UPDATE;
        IF captured.kind<>'commerce_capture' OR captured.scope<>'core-commerce'
          OR captured.parent_journal_id<>reservation.id OR captured.payer_id<>reservation.payer_id THEN
            RAISE EXCEPTION 'original capture changed' USING ERRCODE='P1004';
        END IF;
        IF captured.payer_id=captured.payee_id THEN RETURN NULL; END IF;
    END IF;

    -- Existing four-bucket wallets acquire the two zero-valued source buckets
    -- in one deterministic owner order, before any balance locks or split.
    FOR participant IN
        SELECT DISTINCT owner_id
        FROM (VALUES(o.buyer_account_id),(o.seller_account_id)) parties(owner_id)
        ORDER BY owner_id
    LOOP
        PERFORM core_billing.open_ledger_wallet(participant);
    END LOOP;
    PERFORM b.ledger_account_id FROM core_billing.balance_state b
      JOIN core_billing.ledger_accounts a ON a.id=b.ledger_account_id
      WHERE a.owner_account_id IN (o.buyer_account_id,o.seller_account_id)
      ORDER BY b.ledger_account_id FOR NO KEY UPDATE OF b;
    SELECT id INTO STRICT buyer_sales FROM core_billing.ledger_accounts
        WHERE owner_account_id=o.buyer_account_id AND bucket='sales_credit';
    SELECT id INTO STRICT buyer_sales_held FROM core_billing.ledger_accounts
        WHERE owner_account_id=o.buyer_account_id AND bucket='sales_reserved';
    SELECT id INTO STRICT seller_sales FROM core_billing.ledger_accounts
        WHERE owner_account_id=o.seller_account_id AND bucket='sales_credit';
    SELECT coalesce(sum(e.delta_units),0)::BIGINT INTO reserved_sales
        FROM core_billing.ledger_entries e
        WHERE e.journal_id=reservation.id AND e.ledger_account_id=buyer_sales_held AND e.delta_units>0;
    IF reserved_sales>reservation.amount_units THEN
        RAISE EXCEPTION 'original reservation source exceeds principal' USING ERRCODE='P1004';
    END IF;

    IF capture_remaining THEN
        IF o.state<>'paid' OR o.settlement_journal_id IS NOT NULL OR units<>o.credits-returned THEN
            RAISE EXCEPTION 'not the original remaining capture' USING ERRCODE='P1004';
        END IF;
        parent:=reservation.id; journal_kind:='commerce_capture';
        payer:=reservation.payer_id; source_wallet:=reservation.payee_id;
        SELECT id INTO STRICT payee FROM core_billing.ledger_accounts
            WHERE owner_account_id=o.seller_account_id AND bucket='wallet';
        -- Earlier paid-state refunds already returned their sales-first slice.
        -- Capture only the sources still held for this order.
        sales_units:=reserved_sales-least(reserved_sales,returned);
        ordinary_units:=units-sales_units;
        source_sales:=buyer_sales_held; recipient_sales:=seller_sales;
        debit_wallet:=ordinary_units; debit_debt:=0;
    ELSIF o.state='paid' AND o.settlement_journal_id IS NULL THEN
        parent:=reservation.id; journal_kind:='refund_commerce';
        payer:=reservation.payee_id; payee:=reservation.payer_id;
        sales_units:=least(reserved_sales,returned+units)-least(reserved_sales,returned);
        ordinary_units:=units-sales_units;
        source_wallet:=payer; source_sales:=buyer_sales_held; recipient_sales:=buyer_sales;
        debit_wallet:=ordinary_units; debit_debt:=0;
    ELSIF o.state='settled' AND o.settlement_journal_id IS NOT NULL THEN
        parent:=captured.id; journal_kind:='refund_commerce';
        payer:=captured.payee_id; payee:=captured.payer_id; source_wallet:=payer;
        source_sales:=seller_sales; recipient_sales:=buyer_sales;
        -- The capture may follow earlier paid-state refunds. Its actual seller
        -- sales credit, not the initial reservation, is the refundable source.
        SELECT coalesce(sum(e.delta_units),0)::BIGINT INTO captured_sales
            FROM core_billing.ledger_entries e
            WHERE e.journal_id=captured.id AND e.ledger_account_id=seller_sales AND e.delta_units>0;
        SELECT coalesce(sum(j.amount_units),0)::BIGINT INTO refunded_after_capture
            FROM core_billing.ledger_journals j
            WHERE j.parent_journal_id=captured.id
              AND j.kind IN ('refund','refund_topup','refund_commerce','reverse');
        IF captured_sales>captured.amount_units OR refunded_after_capture>captured.amount_units THEN
            RAISE EXCEPTION 'original capture source or compensation changed' USING ERRCODE='P1004';
        END IF;
        IF units>captured.amount_units-refunded_after_capture THEN
            RAISE EXCEPTION 'cumulative capture refund exceeds original principal' USING ERRCODE='P1005';
        END IF;
        sales_units:=least(captured_sales,refunded_after_capture+units)
            -least(captured_sales,refunded_after_capture);
        ordinary_units:=units-sales_units;
        SELECT a.id INTO STRICT source_debt FROM core_billing.ledger_accounts a
            WHERE a.owner_account_id=o.seller_account_id AND a.bucket='debt';
        SELECT least(balance_units,ordinary_units) INTO STRICT debit_wallet
            FROM core_billing.balance_state WHERE ledger_account_id=source_wallet;
        debit_debt:=ordinary_units-debit_wallet;
        SELECT coalesce(sum(e.delta_units),0)::BIGINT INTO original_repayment FROM core_billing.ledger_entries e
            WHERE e.journal_id=captured.id AND e.ledger_account_id=source_debt AND e.delta_units>0;
        SELECT coalesce(sum(-e.delta_units::NUMERIC),0) INTO restored FROM core_billing.ledger_entries e
            JOIN core_billing.ledger_journals j ON j.id=e.journal_id
            WHERE j.parent_journal_id=captured.id
              AND j.kind IN ('refund','refund_topup','refund_commerce','reverse')
              AND e.ledger_account_id=source_debt AND e.delta_units<0;
        IF debit_debt>original_repayment-restored THEN
            RAISE EXCEPTION 'original seller funds temporarily unavailable' USING ERRCODE='P1003';
        END IF;
    ELSE
        RAISE EXCEPTION 'original order cannot be refunded' USING ERRCODE='P1004';
    END IF;
    IF sales_units<0 OR ordinary_units<0 OR sales_units>units THEN
        RAISE EXCEPTION 'original funding source is inconsistent' USING ERRCODE='P1004';
    END IF;

    SELECT a.id,b.balance_units INTO STRICT recipient_debt,recipient_debt_balance
        FROM core_billing.ledger_accounts wallet JOIN core_billing.ledger_accounts a
          ON a.owner_account_id=wallet.owner_account_id AND a.bucket='debt'
        JOIN core_billing.balance_state b ON b.ledger_account_id=a.id WHERE wallet.id=payee;
    -- Only the ordinary source can repay debt or become ordinary wallet funds.
    -- Sales credit never covers an ordinary shortfall or changes into debt.
    incoming_debt:=least(ordinary_units::NUMERIC,greatest(-recipient_debt_balance::NUMERIC,0))::BIGINT;
    incoming_wallet:=ordinary_units-incoming_debt;
    legs:=jsonb_build_array(jsonb_build_object('id',source_wallet,'units',-debit_wallet),
        jsonb_build_object('id',source_sales,'units',-sales_units),
        jsonb_build_object('id',payee,'units',incoming_wallet),
        jsonb_build_object('id',recipient_debt,'units',incoming_debt),
        jsonb_build_object('id',recipient_sales,'units',sales_units));
    IF debit_debt>0 THEN
        legs:=legs||jsonb_build_array(jsonb_build_object('id',source_debt,'units',-debit_debt));
    END IF;
    -- Merge shared parties before validating totals or inserting any entry.
    SELECT coalesce(jsonb_agg(jsonb_build_object('id',id,'units',delta) ORDER BY id),'[]'::JSONB) INTO legs
    FROM (
        SELECT (value->>'id')::BIGINT AS id,sum((value->>'units')::NUMERIC) AS delta
        FROM jsonb_array_elements(legs) GROUP BY (value->>'id')::BIGINT
    ) grouped WHERE delta<>0;
    IF EXISTS (
        SELECT a.owner_account_id
        FROM core_billing.ledger_accounts a
        JOIN core_billing.balance_state b ON b.ledger_account_id=a.id
        LEFT JOIN (
            SELECT (value->>'id')::BIGINT AS id,(value->>'units')::NUMERIC AS delta
            FROM jsonb_array_elements(legs)
        ) changes ON changes.id=a.id
        WHERE a.owner_account_id IN (o.buyer_account_id,o.seller_account_id)
        GROUP BY a.owner_account_id
        HAVING sum(b.balance_units::NUMERIC+coalesce(changes.delta,0))
            FILTER(WHERE a.bucket IN ('wallet','sales_credit'))>9223372036854775807::NUMERIC
            OR sum(b.balance_units::NUMERIC+coalesce(changes.delta,0))
            FILTER(WHERE a.bucket IN ('reserved','sales_reserved'))>9223372036854775807::NUMERIC
    ) THEN
        RAISE EXCEPTION 'aggregate wallet amount overflow' USING ERRCODE='22003';
    END IF;

    INSERT INTO core_billing.ledger_journals(scope,operation_key,kind,payer_id,payee_id,amount_units,parent_journal_id,actor_user_id,reason)
      VALUES('core-commerce',p_operation_key,journal_kind,payer,payee,units,parent,actor_id,'Original order partial refund/capture') RETURNING id INTO journal;
    FOR leg IN SELECT (value->>'id')::BIGINT AS id,(value->>'units')::BIGINT AS delta
        FROM jsonb_array_elements(legs) ORDER BY (value->>'id')::BIGINT LOOP
        INSERT INTO core_billing.ledger_entries(journal_id,ledger_account_id,delta_units) VALUES(journal,leg.id,leg.delta);
    END LOOP;
    INSERT INTO core_billing.ledger_operations(scope,operation_key,request,result)
        VALUES('core-commerce',p_operation_key,frozen_request,jsonb_build_object('status','posted','journal_id',journal,'entries','[]'::jsonb));
    RETURN journal;
END $$;
REVOKE ALL ON FUNCTION core_commerce.post_refund_delta(BIGINT,TEXT,JSONB,BIGINT,BIGINT,BOOLEAN) FROM PUBLIC;

-- Owner-only receipt for the exact Core93 -> Core94 offline upgrade.
CREATE TABLE core_meta.git_store_sales_credit_upgrades (
    upgrade_id TEXT PRIMARY KEY,
    request_sha256 BYTEA NOT NULL CHECK(octet_length(request_sha256)=32),
    request JSONB NOT NULL CHECK(jsonb_typeof(request)='object'),
    preserved_data_sha256 BYTEA NOT NULL CHECK(octet_length(preserved_data_sha256)=32),
    preserved_permissions_sha256 BYTEA NOT NULL CHECK(octet_length(preserved_permissions_sha256)=32),
    successor_catalog_sha256 BYTEA NOT NULL CHECK(octet_length(successor_catalog_sha256)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER git_store_sales_credit_upgrades_immutable BEFORE UPDATE OR DELETE ON core_meta.git_store_sales_credit_upgrades
    FOR EACH ROW EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER git_store_sales_credit_upgrades_no_truncate BEFORE TRUNCATE ON core_meta.git_store_sales_credit_upgrades
    FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
REVOKE ALL ON core_meta.git_store_sales_credit_upgrades FROM PUBLIC;
