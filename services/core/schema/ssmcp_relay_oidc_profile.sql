-- Explicit owner migration for the optional LMM SSMCP relay.
-- The registered browser client may request OpenID alone, or OpenID and the
-- public handle. Every non-registered OAuth client keeps its existing rules.
DO $profile$
DECLARE
    target record;
    before_check text;
    after_check text;
    old_scope text;
    profile_scopes text;
BEGIN
    FOR target IN SELECT * FROM (VALUES
        ('families', 'families_check1', 'scopes'),
        ('authorization_requests', 'authorization_requests_check1', 'requested_scopes'),
        ('authorization_requests', 'authorization_requests_check3', 'granted_scopes'),
        ('authorization_codes', 'authorization_codes_check1', 'scopes')
    ) AS checks(table_name, constraint_name, scope_column)
    LOOP
        SELECT pg_get_expr(c.conbin, c.conrelid) INTO STRICT before_check
        FROM pg_constraint c
        WHERE c.conrelid=to_regclass('core_oauth.' || target.table_name)
          AND c.conname=target.constraint_name AND c.contype='c' AND c.convalidated;
        old_scope := format('%I = ARRAY[''openid''::text]', target.scope_column);
        IF cardinality(string_to_array(before_check,old_scope)) <> 2 THEN
            RAISE EXCEPTION 'Unexpected registered OAuth constraint: %', target.constraint_name;
        END IF;
        profile_scopes := format(
            '%I IN (ARRAY[''openid'']::text[], ARRAY[''openid'',''profile'']::text[], ARRAY[''profile'',''openid'']::text[])',
            target.scope_column);
        after_check := replace(before_check,old_scope,profile_scopes);
        EXECUTE format('ALTER TABLE core_oauth.%I DROP CONSTRAINT %I, ADD CONSTRAINT %I CHECK (%s)',
            target.table_name,target.constraint_name,target.constraint_name,after_check);
    END LOOP;
END
$profile$;
