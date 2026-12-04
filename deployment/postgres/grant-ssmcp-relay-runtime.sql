\set ON_ERROR_STOP on
BEGIN;
GRANT USAGE ON SCHEMA core_ssmcp_relay TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_ssmcp_relay.reserve(text, text, boolean, bigint) TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_ssmcp_relay.overview(bigint) TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_ssmcp_relay.buy(bigint, text) TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_ssmcp_relay.set_limit(bigint, bigint) TO :"runtime_role";
COMMIT;
