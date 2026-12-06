-- Exact Core91 -> Core92: publication and cache writers share one capacity.
CREATE FUNCTION public.routing_affinity_capacity() RETURNS INTEGER
LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path=pg_catalog AS $$
DECLARE
    policy JSONB;
    capacity INTEGER;
BEGIN
    SELECT c.document->'channel_affinity' INTO policy
    FROM public.routing_active_release a
    JOIN public.routing_config_versions c ON c.version=a.config_version AND c.sealed
    WHERE a.singleton;
    IF NOT FOUND THEN
        RETURN NULL;
    END IF;
    IF policy IS NULL OR policy='null'::jsonb THEN
        RETURN 0;
    END IF;
    IF jsonb_typeof(policy) IS DISTINCT FROM 'object'
        OR jsonb_typeof(policy->'enabled') IS DISTINCT FROM 'boolean'
        OR jsonb_typeof(policy->'max_entries') IS DISTINCT FROM 'number'
        OR (policy->>'max_entries') COLLATE "C" !~ '^[1-9][0-9]{0,6}$'
    THEN
        RAISE EXCEPTION 'invalid published affinity capacity' USING ERRCODE='22023';
    END IF;
    capacity := (policy->>'max_entries')::integer;
    IF capacity > 1000000 THEN
        RAISE EXCEPTION 'invalid published affinity capacity' USING ERRCODE='22023';
    END IF;
    RETURN CASE WHEN (policy->>'enabled')::boolean THEN capacity ELSE 0 END;
END
$$;
REVOKE ALL ON FUNCTION public.routing_affinity_capacity() FROM PUBLIC;

-- The row's MVCC version makes a snapshot publisher retry if a cache writer
-- committed after its snapshot. It carries no duplicate policy or counter.
CREATE TABLE core_channels.affinity_writes (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK(singleton)
);
INSERT INTO core_channels.affinity_writes DEFAULT VALUES;
REVOKE ALL ON core_channels.affinity_writes FROM PUBLIC;
CREATE FUNCTION public.routing_affinity_lock() RETURNS VOID
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog AS $$
BEGIN
    PERFORM pg_advisory_xact_lock(730814197,193617101);
    UPDATE core_channels.affinity_writes SET singleton=singleton WHERE singleton;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'affinity write fence is absent' USING ERRCODE='23514';
    END IF;
END
$$;
REVOKE ALL ON FUNCTION public.routing_affinity_lock() FROM PUBLIC;

CREATE FUNCTION core_channels.enforce_affinity_capacity() RETURNS VOID
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog AS $$
DECLARE capacity INTEGER;
BEGIN
    -- The pointer's row lock precedes this lock. Cache writers never lock it.
    PERFORM public.routing_affinity_lock();
    capacity := public.routing_affinity_capacity();
    IF capacity IS NOT NULL THEN
        DELETE FROM core_channels.affinity_cache WHERE key_sha256 IN (
            SELECT key_sha256 FROM core_channels.affinity_cache
            ORDER BY touched_at DESC,key_sha256 OFFSET capacity
        );
    END IF;
END
$$;
REVOKE ALL ON FUNCTION core_channels.enforce_affinity_capacity() FROM PUBLIC;

CREATE FUNCTION core_channels.apply_affinity_capacity() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog AS $$
BEGIN
    PERFORM core_channels.enforce_affinity_capacity();
    RETURN NEW;
END
$$;
REVOKE ALL ON FUNCTION core_channels.apply_affinity_capacity() FROM PUBLIC;
CREATE TRIGGER routing_affinity_capacity
AFTER INSERT OR UPDATE OF config_version ON public.routing_active_release
FOR EACH ROW EXECUTE FUNCTION core_channels.apply_affinity_capacity();

-- Bring an already-published Core91 policy into effect in this owner transaction.
DO $$
BEGIN
    PERFORM singleton FROM public.routing_active_release WHERE singleton FOR UPDATE;
    PERFORM core_channels.enforce_affinity_capacity();
END
$$;

CREATE TABLE core_meta.route_affinity_capacity_upgrades (
    upgrade_id TEXT PRIMARY KEY CHECK(octet_length(upgrade_id) BETWEEN 16 AND 96),
    request_sha256 BYTEA NOT NULL CHECK(octet_length(request_sha256)=32),
    request JSONB NOT NULL CHECK(jsonb_typeof(request)='object'),
    preserved_data_sha256 BYTEA NOT NULL CHECK(octet_length(preserved_data_sha256)=32),
    preserved_permissions_sha256 BYTEA NOT NULL CHECK(octet_length(preserved_permissions_sha256)=32),
    successor_catalog_sha256 BYTEA NOT NULL CHECK(octet_length(successor_catalog_sha256)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER route_affinity_capacity_upgrades_immutable
BEFORE UPDATE OR DELETE ON core_meta.route_affinity_capacity_upgrades
FOR EACH ROW EXECUTE FUNCTION core_billing.ledger_immutable();
CREATE TRIGGER route_affinity_capacity_upgrades_no_truncate
BEFORE TRUNCATE ON core_meta.route_affinity_capacity_upgrades
FOR EACH STATEMENT EXECUTE FUNCTION core_billing.ledger_immutable();
REVOKE ALL ON core_meta.route_affinity_capacity_upgrades FROM PUBLIC;
