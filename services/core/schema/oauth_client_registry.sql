-- Owner-installed registry for developer applications. Built-in client IDs
-- remain bound to their existing grant contracts.
CREATE SCHEMA core_oauth_registry;

CREATE TABLE core_oauth_registry.clients (
    id TEXT PRIMARY KEY CHECK (id ~ '^lmm_app_[0-9a-f]{64}$'),
    owner_user_id BIGINT REFERENCES core_identity.users(id),
    created_by BIGINT NOT NULL REFERENCES core_identity.users(id),
    name TEXT NOT NULL CHECK (octet_length(name) BETWEEN 1 AND 128),
    kind TEXT NOT NULL CHECK (kind IN ('web', 'native')),
    redirect_uris TEXT[] NOT NULL CHECK (cardinality(redirect_uris) BETWEEN 1 AND 10),
    created_at TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp(),
    disabled_at TIMESTAMPTZ,
    disabled_by BIGINT REFERENCES core_identity.users(id),
    CHECK ((disabled_at IS NULL) = (disabled_by IS NULL)),
    CHECK (disabled_at IS NULL OR disabled_at >= created_at)
);

CREATE INDEX oauth_registry_clients_owner
    ON core_oauth_registry.clients (owner_user_id, created_at DESC, id);

REVOKE ALL ON SCHEMA core_oauth_registry FROM PUBLIC;
REVOKE ALL ON ALL TABLES IN SCHEMA core_oauth_registry FROM PUBLIC;

-- Keep every legacy condition. Registered clients use only the login scope.
DO $registry$
DECLARE
    target RECORD;
    old_check TEXT;
BEGIN
    FOR target IN
        SELECT * FROM (VALUES
          ('families', 'families_client_id_check', 'true'),
          ('families', 'families_check1',
           'issuance_kind=''browser'' AND purpose=''read_only'' AND budget_credits IS NULL AND scopes=ARRAY[''openid'']::text[]'),
          ('authorization_requests', 'authorization_requests_client_id_check', 'true'),
          ('authorization_requests', 'authorization_requests_check1',
           'requested_scopes=ARRAY[''openid'']::text[]'),
          ('authorization_requests', 'authorization_requests_check3',
           '(user_id IS NULL AND owner_account_id IS NULL AND user_version IS NULL AND sid IS NULL AND cardinality(granted_scopes)=0) OR (user_id IS NOT NULL AND owner_account_id IS NOT NULL AND user_version IS NOT NULL AND sid IS NOT NULL AND granted_scopes=ARRAY[''openid'']::text[])'),
          ('authorization_codes', 'authorization_codes_client_id_check', 'true'),
          ('authorization_codes', 'authorization_codes_check1', 'scopes=ARRAY[''openid'']::text[]')
        ) AS rules(table_name, constraint_name, registered_check)
    LOOP
        SELECT pg_get_expr(c.conbin, c.conrelid) INTO STRICT old_check
          FROM pg_constraint c
          WHERE c.conrelid = to_regclass('core_oauth.' || target.table_name)
            AND c.conname = target.constraint_name AND c.contype = 'c';
        EXECUTE format('ALTER TABLE core_oauth.%I DROP CONSTRAINT %I, ADD CONSTRAINT %I CHECK
            (CASE WHEN client_id ~ %L THEN (%s) ELSE (%s) END)',
            target.table_name,target.constraint_name,target.constraint_name,
            '^lmm_app_[0-9a-f]{64}$',target.registered_check,old_check);
    END LOOP;
END
$registry$;

CREATE FUNCTION core_oauth_registry.verify_registered_client()
RETURNS TRIGGER LANGUAGE plpgsql SET search_path=pg_catalog AS $registry$
BEGIN
    IF NEW.client_id ~ '^lmm_app_[0-9a-f]{64}$'
       AND NOT EXISTS(SELECT 1 FROM core_oauth_registry.clients c WHERE c.id=NEW.client_id)
    THEN
        RAISE EXCEPTION 'unknown OAuth client registration' USING ERRCODE='23503';
    END IF;
    RETURN NEW;
END
$registry$;
CREATE TRIGGER registered_client_binding BEFORE INSERT ON core_oauth.families
FOR EACH ROW EXECUTE FUNCTION core_oauth_registry.verify_registered_client();
CREATE TRIGGER registered_client_binding BEFORE INSERT ON core_oauth.authorization_requests
FOR EACH ROW EXECUTE FUNCTION core_oauth_registry.verify_registered_client();
CREATE TRIGGER registered_client_binding BEFORE INSERT ON core_oauth.authorization_codes
FOR EACH ROW EXECUTE FUNCTION core_oauth_registry.verify_registered_client();
REVOKE ALL ON FUNCTION core_oauth_registry.verify_registered_client() FROM PUBLIC;

CREATE TABLE core_meta.oauth_client_registry_upgrades (
    upgrade_id TEXT PRIMARY KEY CHECK(octet_length(upgrade_id) BETWEEN 16 AND 96),
    request_sha256 BYTEA NOT NULL CHECK(octet_length(request_sha256)=32),
    request JSONB NOT NULL,
    preserved_data_sha256 BYTEA NOT NULL CHECK(octet_length(preserved_data_sha256)=32),
    preserved_permissions_sha256 BYTEA NOT NULL CHECK(octet_length(preserved_permissions_sha256)=32),
    successor_catalog_sha256 BYTEA NOT NULL CHECK(octet_length(successor_catalog_sha256)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER oauth_client_registry_upgrades_immutable BEFORE UPDATE OR DELETE
ON core_meta.oauth_client_registry_upgrades FOR EACH ROW EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER oauth_client_registry_upgrades_no_truncate BEFORE TRUNCATE
ON core_meta.oauth_client_registry_upgrades FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
REVOKE ALL ON core_meta.oauth_client_registry_upgrades FROM PUBLIC;
