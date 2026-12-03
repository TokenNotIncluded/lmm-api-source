-- Explicit Core90 -> Core91 extension for the shared registration policy.
CREATE FUNCTION core_identity.read_registration_policy() RETURNS JSONB
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT value::jsonb FROM core_console.options WHERE key = 'IdentityRegistrationPolicyV1'
$$;
REVOKE ALL ON FUNCTION core_identity.read_registration_policy() FROM PUBLIC;

CREATE FUNCTION core_console.write_registration_policy(p_policy JSONB) RETURNS BIGINT
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    result BIGINT;
    method TEXT;
BEGIN
    IF jsonb_typeof(p_policy) IS DISTINCT FROM 'object'
        OR p_policy - ARRAY['enabled','email','oauth','disabled_methods'] <> '{}'::jsonb
        OR jsonb_typeof(p_policy->'enabled') IS DISTINCT FROM 'boolean'
        OR jsonb_typeof(p_policy->'email') IS DISTINCT FROM 'boolean'
        OR jsonb_typeof(p_policy->'oauth') IS DISTINCT FROM 'boolean'
        OR jsonb_typeof(p_policy->'disabled_methods') IS DISTINCT FROM 'array'
    THEN
        RAISE EXCEPTION 'invalid registration policy' USING ERRCODE = '22023';
    END IF;
    IF jsonb_array_length(p_policy->'disabled_methods') > 256 THEN
        RAISE EXCEPTION 'too many registration selectors' USING ERRCODE = '22023';
    END IF;
    FOR method IN SELECT jsonb_array_elements_text(p_policy->'disabled_methods') LOOP
        IF method IS NULL OR (
            method NOT IN ('google','github','linuxdo','discord','telegram','oidc','wechat','custom_oauth')
            AND method COLLATE "C" !~ '^custom:[a-z0-9-]{1,64}$'
            AND NOT (
                method COLLATE "C" ~ '^federated:[1-9][0-9]{0,18}$' AND
                (length(method) < 29 OR method COLLATE "C" <= 'federated:9223372036854775807')
            )
        ) THEN
            RAISE EXCEPTION 'invalid registration selector' USING ERRCODE = '22023';
        END IF;
    END LOOP;
    PERFORM core_console.lock_public_options();
    -- The same transaction lock as Core account creation.
    PERFORM pg_advisory_xact_lock(741803121::bigint);
    INSERT INTO core_console.options AS o(key,value)
    VALUES ('IdentityRegistrationPolicyV1',p_policy::text)
    ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value,
        revision = o.revision + 1, updated_at = statement_timestamp()
    RETURNING revision INTO result;
    RETURN result;
END
$$;
REVOKE ALL ON FUNCTION core_console.write_registration_policy(JSONB) FROM PUBLIC;

-- Exact offline upgrade receipt with owner-only access.
CREATE TABLE core_meta.registration_options_upgrades (
    upgrade_id TEXT PRIMARY KEY,
    request_sha256 BYTEA NOT NULL CHECK(octet_length(request_sha256)=32),
    request JSONB NOT NULL CHECK(jsonb_typeof(request)='object'),
    preserved_data_sha256 BYTEA NOT NULL CHECK(octet_length(preserved_data_sha256)=32),
    preserved_permissions_sha256 BYTEA NOT NULL CHECK(octet_length(preserved_permissions_sha256)=32),
    successor_catalog_sha256 BYTEA NOT NULL CHECK(octet_length(successor_catalog_sha256)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER registration_options_upgrades_immutable BEFORE UPDATE OR DELETE ON core_meta.registration_options_upgrades
    FOR EACH ROW EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER registration_options_upgrades_no_truncate BEFORE TRUNCATE ON core_meta.registration_options_upgrades
    FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
REVOKE ALL ON core_meta.registration_options_upgrades FROM PUBLIC;
