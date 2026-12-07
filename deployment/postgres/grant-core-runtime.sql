-- Explicit offline GRANTs after the complete fresh lmm-core init-db transaction.
-- This script is additive by default. To remove old optional ACLs, run the
-- reviewed deployment/postgres/revoke-core-runtime.sql reset with
-- confirm_revoke=true, then re-run this script with the final feature flags.
-- No role passwords, automatic startup hook, wildcard grants or default ACLs.
\set ON_ERROR_STOP on
\if :{?owner_role}
\else
\set owner_role lmm_core_owner
\endif
\if :{?runtime_role}
\else
\set runtime_role lmm_core_runtime
\endif
\if :{?enable_federated_auth}
\else
\set enable_federated_auth false
\endif
\if :{?enable_events}
\else
\set enable_events false
\endif
\if :{?enable_console}
\else
\set enable_console false
\endif
\if :{?enable_models}
\else
\set enable_models false
\endif
\if :{?enable_images}
\else
\set enable_images false
\endif
\if :{?enable_web_identity}
\else
\set enable_web_identity false
\endif
\if :{?enable_commerce}
\else
\set enable_commerce false
\endif
\if :{?enable_directory_ads}
\else
\set enable_directory_ads false
\endif
\if :{?enable_payments}
\else
\set enable_payments false
\endif

\if :{?enable_oauth2}
\else
\set enable_oauth2 false
\endif
\if :{?enable_market_oauth}
\else
\set enable_market_oauth false
\endif
\if :{?enable_humangrant}
\else
\set enable_humangrant false
\endif

\if :{?enable_assistant_tools}
\else
\set enable_assistant_tools false
\endif
\if :{?enable_assistant}
\else
\set enable_assistant false
\endif
\if :{?enable_assistant_agent}
\else
\set enable_assistant_agent false
\endif
\if :{?enable_tool_market}
\else
\set enable_tool_market false
\endif
\if :{?enable_support_projection}
\else
\set enable_support_projection false
\endif
-- Assistant model execution uses the existing charging/model authority.
\if :enable_assistant_agent
\set enable_assistant true
\endif
\if :enable_assistant
\set enable_models true
\endif
\if :enable_images
\set enable_models true
\endif

-- @mark deployment.database-authority role=permissions
\if :{?enable_wallet}
\else
\set enable_wallet false
\endif
\if :{?enable_bounties}
\else
\set enable_bounties false
\endif
\if :{?enable_community}
\else
\set enable_community false
\endif
BEGIN;
SET LOCAL statement_timeout = '5s';
SELECT current_database() AS core_database \gset
SELECT EXISTS (
    SELECT FROM pg_roles r WHERE r.rolname = :'runtime_role' AND r.rolcanlogin
      AND NOT (r.rolsuper OR r.rolcreatedb OR r.rolcreaterole OR r.rolreplication OR r.rolbypassrls)
) AND EXISTS (
    SELECT FROM pg_roles r WHERE r.rolname = :'owner_role' AND NOT r.rolcanlogin
) AND EXISTS (
    SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
    WHERE n.nspname='core_meta' AND c.relname='schema_contract'
      AND c.relowner=(SELECT oid FROM pg_roles WHERE rolname=:'owner_role')
) AND NOT EXISTS (
    SELECT FROM pg_roles r WHERE r.rolname <> :'runtime_role' AND (
      pg_has_role(:'runtime_role', r.oid, 'SET')
      OR pg_has_role(:'runtime_role', r.oid, 'MEMBER WITH ADMIN OPTION')
      OR pg_has_role(:'runtime_role', r.oid, 'USAGE'))
) AS runtime_role_safe \gset
\if :runtime_role_safe
\else
\echo 'Refusing unsafe runtime role or login-enabled installation owner.'
ROLLBACK;
-- psql \quit ignores an exit status, so a refused script would otherwise
-- leave the process successful after this rollback. ON_ERROR_STOP is set above.
DO $$ BEGIN
    RAISE EXCEPTION 'Refusing unsafe runtime role or login-enabled installation owner.';
END $$;
\endif

REVOKE CREATE, TEMPORARY ON DATABASE :"core_database" FROM PUBLIC;
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT CONNECT ON DATABASE :"core_database" TO :"runtime_role";
GRANT USAGE ON SCHEMA core_meta, core_identity, core_billing TO :"runtime_role";
SELECT to_regprocedure('core_identity.read_registration_policy()') IS NOT NULL AS registration_reader \gset
\if :registration_reader
GRANT EXECUTE ON FUNCTION core_identity.read_registration_policy() TO :"runtime_role";
\endif
GRANT SELECT ON core_meta.schema_contract, core_meta.component_contract,
    core_meta.runtime_contract, core_meta.schema_upgrades, core_meta.component_upgrades,
    core_meta.ledger_revisions, core_meta.core59_to62_upgrades TO :"runtime_role";
-- Historical source receipts and logs are imported offline. Runtime only reads.
GRANT USAGE ON SCHEMA core_history TO :"runtime_role";
GRANT SELECT ON core_history.sources, core_history.log_records,
    core_history.scope_receipts,core_history.finance_sources,
    core_history.finance_users,core_history.finance_topups,
    core_history.finance_native_payments TO :"runtime_role";
-- BEGIN history-quota-aggregates runtime grants
-- Imported legacy hourly usage aggregates and passkey handles are read-only.
GRANT SELECT ON core_history.quota_aggregates, core_history.legacy_passkey_handles
    TO :"runtime_role";
-- END history-quota-aggregates runtime grants
-- Operational jobs delete only their frozen historical-log scope through one
-- bounded function. Native financial evidence remains append-only.
GRANT USAGE ON SCHEMA core_operations TO :"runtime_role";
GRANT SELECT,INSERT ON core_operations.log_cleanup_jobs TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_operations.log_cleanup_jobs_id_seq TO :"runtime_role";
GRANT SELECT,INSERT,UPDATE,DELETE ON core_operations.instances TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_operations.run_log_cleanup_batch() TO :"runtime_role";
GRANT USAGE ON SCHEMA core_request_limits TO :"runtime_role";
GRANT SELECT ON core_request_limits.policy,core_request_limits.auto_policy TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_request_limits.admit(bigint,text,text),
    core_request_limits.write_policy(bigint,boolean,integer,integer,jsonb,bigint),
    core_request_limits.write_auto_groups(bigint,text[],bigint) TO :"runtime_role";
-- Verified registration proof may append a qualification, never edit campaign
-- policy, the installation HMAC key, qualification holds or reward history.
GRANT USAGE ON SCHEMA core_gift TO :"runtime_role";
GRANT SELECT ON core_gift.risk_key, core_gift.policy,
    core_gift.qualifications TO :"runtime_role";
GRANT INSERT ON core_gift.qualifications TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_gift.lock_eligibility(bigint) TO :"runtime_role";
GRANT SELECT ON core_billing.ledger_accounts, core_billing.balance_state,
    core_billing.ledger_operations, core_billing.ledger_journals,
    core_billing.ledger_entries, core_billing.opening_import_runs,
    core_billing.opening_imports, core_billing.account_opening_counters,
    core_billing.legacy_escrow_batch_runs, core_billing.legacy_escrow_projects,
    core_billing.legacy_escrow_claims, core_billing.legacy_escrow_disputes,
    core_billing.legacy_escrow_state, core_billing.legacy_escrow_operations,
    core_billing.legacy_pending_liabilities,
    core_billing.legacy_pending_liability_receipts TO :"runtime_role";
-- Identity mounts read-only usage projections even when model execution is off.
-- Receipt validation needs all four evidence tables; this grants no charging writes.
GRANT USAGE ON SCHEMA core_charging TO :"runtime_role";
GRANT SELECT ON core_charging.requests, core_charging.usage_events,
    core_charging.ledger_commands, core_charging.refunds TO :"runtime_role";
-- Imported administrator approval remains owner-only. Runtime reads frozen
-- facts for guarded identity changes and the complete permission snapshot.
-- Approval receipts and the migration registry are not runtime inputs.
GRANT SELECT ON core_identity.privileged_import_facts,
    core_identity.permission_policies, core_identity.permission_policy_rows TO :"runtime_role";
-- Native provider login must also respect a binding revoked through Web auth.
GRANT USAGE ON SCHEMA core_account_links TO :"runtime_role";
GRANT SELECT ON core_account_links.oauth_states TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE ON core_billing.account_policies TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_billing.open_ledger_wallet(bigint),
    core_billing.post_ledger(jsonb),
    core_billing.legacy_escrow_finalize(jsonb,bigint,bigint) TO :"runtime_role";

-- Abuse administration is checked against canonical superadmin Sessions in Rust.
-- Secrets are host-private references; audit/operations/previews are append-only.
GRANT USAGE ON SCHEMA core_abuse TO :"runtime_role";
GRANT SELECT ON ALL TABLES IN SCHEMA core_abuse TO :"runtime_role";
GRANT UPDATE (revision,document) ON core_abuse.settings TO :"runtime_role";
GRANT INSERT,UPDATE (marked,policy_id,revision) ON core_abuse.user_marks TO :"runtime_role";
GRANT INSERT ON core_abuse.previews,core_abuse.operations,core_abuse.audit,
    core_abuse.registration_observations TO :"runtime_role";
GRANT INSERT,UPDATE (attempts),DELETE ON core_abuse.model_counters TO :"runtime_role";
GRANT INSERT,UPDATE (finished_at),DELETE ON core_abuse.model_leases TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_abuse.audit_id_seq TO :"runtime_role";

-- Explicit identity-owner matrix; no writes to offline group/developer policy.
GRANT SELECT, INSERT, UPDATE ON core_identity.accounts, core_identity.users,
    core_identity.teams, core_identity.memberships, core_identity.credentials,
    core_identity.invites, core_identity.password_logins, core_identity.user_profiles,
    core_identity.company_billing_profiles, core_identity.web_sessions,
    core_identity.api_key_settings, core_identity.mfa_factors,
    core_identity.mfa_enrollments, core_identity.mfa_backup_codes,
    core_identity.mfa_challenges TO :"runtime_role";
GRANT SELECT, INSERT ON core_identity.key_funding_rules,
    core_identity.credential_grants, core_identity.oauth_identities,
    core_identity.audit, core_identity.web_session_credentials,
    core_identity.session_authentication TO :"runtime_role";
GRANT SELECT, INSERT, DELETE ON core_identity.oauth_flows TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE, DELETE ON core_identity.auth_attempts TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_identity.mfa_enrollments_id_seq,
    core_identity.mfa_backup_codes_id_seq TO :"runtime_role";
-- BEGIN native-user-access runtime grants
GRANT SELECT ON core_identity.user_routing_groups TO :"runtime_role";
-- Grant only membership creation and activation; identity/source fields stay immutable.
GRANT INSERT(user_id,group_name,enabled,source_reference), UPDATE(enabled)
    ON core_identity.user_routing_groups TO :"runtime_role";
-- END native-user-access runtime grants
GRANT USAGE ON SEQUENCE core_identity.accounts_id_seq, core_identity.users_id_seq,
    core_identity.teams_id_seq, core_identity.credentials_id_seq,
    core_identity.invites_id_seq, core_identity.audit_id_seq TO :"runtime_role";

-- Email authority and delivery: only the columns changed by the writers.
GRANT SELECT, INSERT ON core_identity.email_addresses, core_identity.email_challenges,
    core_identity.email_rate_buckets, core_identity.email_rate_events,
    core_identity.email_delivery_outbox TO :"runtime_role";
GRANT UPDATE (email_key,user_id,state,email_version,verified_at)
    ON core_identity.email_addresses TO :"runtime_role";
GRANT UPDATE (state,attempts,consumed_at,result_user_id)
    ON core_identity.email_challenges TO :"runtime_role";
GRANT UPDATE (bucket) ON core_identity.email_rate_buckets TO :"runtime_role";
GRANT UPDATE (payload,status,error_class,lease_token,lease_until,smtp_started_at,finished_at)
    ON core_identity.email_delivery_outbox TO :"runtime_role";
-- PostgreSQL row locking needs UPDATE on a column even for FOR SHARE.
GRANT UPDATE (user_id) ON core_identity.session_authentication TO :"runtime_role";

\if :enable_oauth2
-- Native OAuth issues no core credential or spending authority. Only the
-- immutable snapshot's consumption and family scope/revocation are mutable.
GRANT USAGE ON SCHEMA core_oauth TO :"runtime_role";
GRANT SELECT ON core_oauth.contract TO :"runtime_role";
GRANT SELECT, INSERT ON core_oauth.families, core_oauth.authorization_requests,
    core_oauth.authorization_codes, core_oauth.access_tokens,
    core_oauth.refresh_tokens TO :"runtime_role";
GRANT UPDATE (scopes, revoked_at) ON core_oauth.families TO :"runtime_role";
GRANT UPDATE (consumed_at) ON core_oauth.authorization_requests,
    core_oauth.authorization_codes, core_oauth.refresh_tokens TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_oauth.readonly_scope_set(text[]) TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_oauth.client_scope_set(text,text[],boolean) TO :"runtime_role";
\endif

\if :enable_commerce
-- Commerce performs charging and publishes events in the same core transaction.
\set enable_events true
\endif

\if :enable_events
GRANT USAGE ON SCHEMA core_events TO :"runtime_role";
GRANT SELECT, UPDATE (pending_events, pending_bytes) ON core_events.capacity TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE ON core_events.subscriptions, core_events.outbox,
    core_events.deliveries, core_events.inbox TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_events.outbox_id_seq TO :"runtime_role";
\endif

\if :enable_console
GRANT USAGE ON SCHEMA core_console TO :"runtime_role";
GRANT SELECT ON core_console.options, core_console.initialization,
    core_console.announcement_reads TO :"runtime_role";
GRANT INSERT ON core_console.announcement_reads TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_console.lock_public_options(),
    core_console.write_public_option(text,text),
    core_console.write_display_exchange_rate(text),
    core_console.write_ip_access_rules(text) TO :"runtime_role";
SELECT to_regprocedure('core_console.write_registration_policy(jsonb)') IS NOT NULL AS registration_writer \gset
\if :registration_writer
GRANT EXECUTE ON FUNCTION core_console.write_registration_policy(jsonb) TO :"runtime_role";
\endif
-- BEGIN notifications runtime grants
GRANT USAGE ON SCHEMA core_notifications TO :"runtime_role";
GRANT SELECT, INSERT ON core_notifications.preferences, core_notifications.inbox TO :"runtime_role";
GRANT UPDATE(enabled,low_balance_units,below_threshold,revision,updated_at) ON core_notifications.preferences TO :"runtime_role";
GRANT UPDATE(read_at) ON core_notifications.inbox TO :"runtime_role";
GRANT SELECT ON core_notifications.price_events TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_notifications.inbox_id_seq TO :"runtime_role";
-- END notifications runtime grants
-- BEGIN subscriptions runtime grants
GRANT USAGE ON SCHEMA core_subscriptions,core_charging TO :"runtime_role";
GRANT SELECT, INSERT ON core_subscriptions.plans,core_subscriptions.plan_revisions,
    core_subscriptions.commands,core_subscriptions.quotes,core_subscriptions.purchases,
    core_subscriptions.refund_quotes TO :"runtime_role";
GRANT UPDATE(revision,archived) ON core_subscriptions.plans TO :"runtime_role";
GRANT UPDATE(state,result) ON core_subscriptions.quotes TO :"runtime_role";
GRANT UPDATE(canceled_at,refund_journal_id) ON core_subscriptions.purchases TO :"runtime_role";
GRANT UPDATE(result) ON core_subscriptions.refund_quotes TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_subscriptions.plans_id_seq,core_subscriptions.purchases_id_seq TO :"runtime_role";
GRANT SELECT,INSERT,UPDATE(active) ON core_charging.subscriptions TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_charging.subscriptions_id_seq TO :"runtime_role";
GRANT SELECT ON core_charging.requests,core_charging.subscription_opening_consumption TO :"runtime_role";
-- BEGIN subscription-epay runtime grants
GRANT USAGE ON SCHEMA core_subscriptions,core_payments,core_charging TO :"runtime_role";
GRANT SELECT,INSERT ON core_subscriptions.external_prices,core_subscriptions.external_orders,
 core_subscriptions.external_proofs,core_subscriptions.external_grants TO :"runtime_role";
GRANT UPDATE(confirmed_at,canceled_at) ON core_subscriptions.external_orders TO :"runtime_role";
GRANT SELECT,INSERT ON core_payments.provider_identifiers TO :"runtime_role";
GRANT SELECT,INSERT ON core_charging.subscriptions TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_charging.subscriptions_id_seq TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_subscriptions.external_ends_at(JSONB,BIGINT),core_subscriptions.apply_epay_grant(TEXT,TEXT,TEXT) TO :"runtime_role";
-- END subscription-epay runtime grants
-- BEGIN subscription-stripe runtime grants
GRANT SELECT,INSERT ON core_subscriptions.stripe_prices,core_subscriptions.stripe_state,
 core_subscriptions.stripe_events,core_subscriptions.stripe_cycles TO :"runtime_role";
GRANT UPDATE(provider_subscription_id,provider_customer_id,status,event_created,event_id,period_start,period_end)
 ON core_subscriptions.stripe_state TO :"runtime_role";
-- END subscription-stripe runtime grants
-- BEGIN subscription-creem runtime grants
-- :runtime_role is supplied only by the explicit owner installer/upgrader.
GRANT SELECT,INSERT ON core_subscriptions.creem_prices,core_subscriptions.creem_state,
 core_subscriptions.creem_events,core_subscriptions.creem_cycles TO :"runtime_role";
GRANT UPDATE(provider_subscription_id,provider_customer_id,status,event_created,event_id,period_start,period_end)
 ON core_subscriptions.creem_state TO :"runtime_role";
-- Existing shared orders/namespace/charging grants remain necessary.
-- No EXECUTE grant, wallet journal authority, upgrade receipt access or DDL.
-- END subscription-creem runtime grants
-- BEGIN subscription-pancake runtime grants
-- Runtime never installs this component and never writes wallet journals here.
GRANT SELECT,INSERT ON core_subscriptions.pancake_prices,core_subscriptions.pancake_orders,core_subscriptions.pancake_events,core_subscriptions.pancake_cycles TO :"runtime_role";
GRANT UPDATE(provider_order_id,status,event_created,event_id,paid_period_start,paid_period_end) ON core_subscriptions.pancake_orders TO :"runtime_role";
-- END subscription-pancake runtime grants
-- BEGIN subscription-reset runtime grants
-- Only the explicit owner installer/upgrader invokes this file. Reset codes and
-- imported grant/plan assertions remain owner-written migration facts.
GRANT SELECT ON core_subscriptions.reset_codes,core_subscriptions.reset_imported_grant_plans TO :"runtime_role";
GRANT SELECT,INSERT ON core_subscriptions.reset_vouchers,core_subscriptions.reset_voucher_redemptions,
    core_subscriptions.reset_previews,core_subscriptions.reset_operations,core_subscriptions.reset_events TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_subscriptions.reset_vouchers_id_seq,core_subscriptions.reset_events_id_seq TO :"runtime_role";
GRANT SELECT,INSERT ON core_charging.subscription_request_resets TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_charging.subscription_plan(bigint),
    core_charging.subscription_base_window(bigint,bigint),
    core_charging.subscription_consumption(bigint,bigint,text) TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_charging.period_window(text,bigint,bigint,bigint),core_charging.subscription_window(bigint,bigint) TO :"runtime_role";
-- END subscription-reset runtime grants
-- END subscriptions runtime grants
-- BEGIN promotions runtime grants
GRANT USAGE ON SCHEMA core_promotions TO :"runtime_role";
GRANT SELECT ON core_promotions.secrets TO :"runtime_role";
GRANT SELECT, INSERT ON core_promotions.campaigns,core_promotions.commands,
    core_promotions.issues,core_promotions.codes,core_promotions.claims TO :"runtime_role";
GRANT UPDATE(revision,title,budget_units,spent_units,reserved_units,max_claims,claims,
    reserved_claims,max_claims_per_user,starts_at,ends_at,enabled) ON core_promotions.campaigns TO :"runtime_role";
GRANT UPDATE(revoked) ON core_promotions.codes TO :"runtime_role";
GRANT SELECT, INSERT ON core_promotions.red_packets,core_promotions.red_packet_items,
    core_promotions.red_packet_claims TO :"runtime_role";
GRANT UPDATE(title,description,cover_image,cover_prompt,draw_mode,per_user_limit,start_at,end_at,
    enabled,updated_at,deleted_at) ON core_promotions.red_packets TO :"runtime_role";
GRANT UPDATE(released_at) ON core_promotions.red_packet_items TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_promotions.red_packets_id_seq,core_promotions.red_packet_items_id_seq,
    core_promotions.red_packet_claims_id_seq TO :"runtime_role";
-- BEGIN legacy-packet-continuity runtime grants
-- Source bases and old claims stay owner-only. Runtime may distribute exactly
-- one bound item or release an unclaimed one; redemption keeps its own authority.
GRANT SELECT ON core_promotions.legacy_red_packet_bases,core_promotions.legacy_red_packet_items,
    core_promotions.legacy_red_packet_claim_links TO :"runtime_role";
GRANT INSERT(claim_id,item_id) ON core_promotions.legacy_red_packet_claim_links TO :"runtime_role";
GRANT UPDATE(released_at) ON core_promotions.legacy_red_packet_items TO :"runtime_role";
GRANT USAGE ON SCHEMA core_payments,core_subscriptions TO :"runtime_role";
GRANT SELECT ON core_subscriptions.reset_codes,core_subscriptions.reset_vouchers,
    core_payments.discount_codes,core_payments.discount_code_tombstones,
    core_payments.discount_reservations,core_payments.legacy_discount_bases,
    core_payments.legacy_discount_holds,core_payments.legacy_discount_owners,
    core_payments.legacy_discount_hold_state,core_payments.discount_code_usage,
    core_payments.legacy_bases,core_payments.legacy_applications,
    core_payments.legacy_discount_consumptions,core_billing.legacy_pending_liabilities,
    core_billing.legacy_pending_liability_receipts TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_payments.lock_legacy_discount_code(BIGINT) TO :"runtime_role";
-- Read only the owner restriction needed by coupon consumption.
GRANT USAGE ON SCHEMA core_weekly,core_payments TO :"runtime_role";
GRANT SELECT(code_id,user_id) ON core_weekly.weekly_discounts TO :"runtime_role";
GRANT SELECT ON core_payments.weekly_discount_owners TO :"runtime_role";
-- END legacy-packet-continuity runtime grants
-- END promotions runtime grants
\endif

\if :enable_models
-- Imported administrator keys may have one owner-attested generation bridge.
-- Native partial-schema fixtures have no migration registry or such keys.
SELECT to_regclass('core_migration.import_runs') IS NOT NULL AS has_key_continuity_registry \gset
\if :has_key_continuity_registry
GRANT USAGE ON SCHEMA core_migration TO :"runtime_role";
GRANT SELECT(migration_id,manifest) ON core_migration.import_runs TO :"runtime_role";
\endif
-- BEGIN channel-accounting runtime grants
GRANT EXECUTE ON FUNCTION public.routing_control_balance_lock() TO :"runtime_role";
GRANT USAGE ON SCHEMA core_channels TO :"runtime_role";
GRANT SELECT,INSERT ON core_channels.identities,core_channels.counter_baselines,
    core_channels.balance_observations TO :"runtime_role";
GRANT UPDATE(retired_at) ON core_channels.identities TO :"runtime_role";
GRANT UPDATE(balance,unit_label,observed_at,kind,credential_id,credential_revision,source_channel_id,recorded_at)
    ON core_channels.balance_observations TO :"runtime_role";
-- END channel-accounting runtime grants
-- BEGIN channel-projection runtime grants
GRANT SELECT,INSERT,UPDATE,DELETE ON core_channels.usage_contributions,core_channels.usage_rollups TO :"runtime_role";
GRANT SELECT,DELETE ON core_channels.projection_dirty TO :"runtime_role";
GRANT SELECT ON core_channels.projection_state,core_channels.opening_sources,core_channels.opening_baselines TO :"runtime_role";
GRANT INSERT ON core_channels.opening_baselines TO :"runtime_role";

-- END channel-projection runtime grants
\ir verify-channel-observations-owner.sql
-- BEGIN channel-observations runtime grants
-- Component46 display observations: no table-wide or receipt privileges.
GRANT SELECT(channel_id,credential_id,credential_revision,binding_sha256,scope,result,started_at,observed_at,duration_ms), INSERT(channel_id,credential_id,credential_revision,binding_sha256,scope,result,started_at,observed_at,duration_ms), UPDATE(credential_id,credential_revision,binding_sha256,scope,result,started_at,observed_at,duration_ms) ON core_channels.catalog_observations TO :"runtime_role";
-- END channel-observations runtime grants
SELECT to_regclass('core_channels.affinity_cache') IS NOT NULL AS has_route_runtime \gset
\if :has_route_runtime
-- BEGIN route-runtime grants
GRANT SELECT, INSERT, DELETE ON core_channels.affinity_cache TO :"runtime_role";
GRANT UPDATE(rule_name,channel_id,binding_sha256,expires_at,touched_at)
    ON core_channels.affinity_cache TO :"runtime_role";
GRANT SELECT, INSERT ON core_channels.route_health TO :"runtime_role";
GRANT UPDATE(disabled_scope,reason,status_code,last_probe_at,latency_ms,next_probe_at,lease_until,generation)
    ON core_channels.route_health TO :"runtime_role";
-- END route-runtime grants
\endif
SELECT to_regprocedure('public.routing_affinity_capacity()') IS NOT NULL AS has_route_affinity_capacity \gset
\if :has_route_affinity_capacity
GRANT EXECUTE ON FUNCTION public.routing_affinity_capacity(),public.routing_affinity_lock() TO :"runtime_role";
\endif
GRANT EXECUTE ON FUNCTION public.routing_control_read(),
    public.routing_control_publish(jsonb,jsonb,bigint,bigint),
    public.routing_control_publish(jsonb,jsonb,jsonb,bigint,bigint),
    public.routing_control_bindings(bigint),
    public.routing_control_secret_read(bigint,bigint),
    public.routing_control_secret_create(bigint,bigint,bigint,text,bytea),
    public.routing_control_secret_list(bigint),
    public.routing_control_secret_remove(bigint,bigint,bigint) TO :"runtime_role";
\set enable_charging true
\else
\set enable_charging false
\endif
\if :enable_commerce
\set enable_charging true
\endif
\if :enable_directory_ads
\set enable_charging true
GRANT USAGE ON SCHEMA core_directory_ads TO :"runtime_role";
GRANT SELECT, INSERT ON core_directory_ads.quotes, core_directory_ads.payments,
    core_directory_ads.refunds TO :"runtime_role";
GRANT UPDATE(confirmation_digest,confirmation_sid,confirmed_sid,confirmed_at)
    ON core_directory_ads.quotes TO :"runtime_role";
GRANT UPDATE(receipt,journal_id) ON core_directory_ads.refunds TO :"runtime_role";
\endif
\if :enable_images
\set enable_charging true
\endif
\if :enable_charging
GRANT USAGE ON SCHEMA core_charging TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE ON core_charging.budgets, core_charging.subscriptions,
    core_charging.ledger_holds TO :"runtime_role";
GRANT SELECT ON core_charging.requests TO :"runtime_role";
GRANT INSERT(id,actor_user_id,key_id,oauth_source,assistant_grant_id,assistant_sponsor_account_id,
    owner_account_id,payer_account_id,fingerprint,worker_digest,spec_digest,price,
    source_subscription_id,source_start,source_end,authorized_at,lease_until,hard_deadline,state,reserved),
    UPDATE(state,reserved,input_tokens,cached_tokens,output_tokens,settled,refunded,lease_until,revision,outcome)
    ON core_charging.requests TO :"runtime_role";
GRANT SELECT, INSERT ON core_charging.budget_checks, core_charging.usage_events,
    core_charging.refunds, core_charging.policy_events,
    core_charging.ledger_commands TO :"runtime_role";
GRANT SELECT ON core_charging.budget_opening_consumption,
    core_charging.subscription_opening_consumption TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (refunded) ON core_charging.external_consumption TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_charging.budgets_id_seq,
    core_charging.subscriptions_id_seq, core_charging.policy_events_id_seq TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_charging.period_window(text,bigint,bigint,bigint),
    core_charging.subscription_window(bigint,bigint),
    core_charging.committed_credits(text,bigint,bigint,bigint) TO :"runtime_role";
-- BEGIN subscription-reset charging runtime grants
GRANT USAGE ON SCHEMA core_subscriptions TO :"runtime_role";
GRANT SELECT ON core_subscriptions.reset_events TO :"runtime_role";
GRANT SELECT,INSERT ON core_charging.subscription_request_resets TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_charging.subscription_base_window(bigint,bigint),
    core_charging.subscription_consumption(bigint,bigint,text) TO :"runtime_role";
-- END subscription-reset charging runtime grants

\endif

\if :enable_web_identity
-- BEGIN affiliate-claims runtime grants
GRANT SELECT,INSERT ON core_identity.affiliate_codes, core_identity.affiliate_registrations TO :"runtime_role";
GRANT SELECT(code,user_id) ON core_identity.legacy_affiliate_aliases TO :"runtime_role";
-- Administrator detail reads recorded invitees and the reviewed cumulative
-- reward counter. Original payment facts and policy columns remain private.
-- BEGIN admin-user-statistics runtime grants
GRANT USAGE ON SCHEMA core_referrals TO :"runtime_role";
GRANT SELECT(user_id,inviter_id) ON core_referrals.bindings TO :"runtime_role";
GRANT SELECT(inviter,granted) ON core_referrals.history TO :"runtime_role";
-- END admin-user-statistics runtime grants
GRANT USAGE ON SCHEMA core_console TO :"runtime_role";
GRANT SELECT(key,value) ON core_console.options TO :"runtime_role";
-- Affiliate previews are immutable; only the durable ledger outcome may be sealed.
GRANT USAGE ON SCHEMA core_wallet TO :"runtime_role";
GRANT SELECT,INSERT(owner_user,account_id,session_id,amount,csrf_digest,expires_at),UPDATE(outcome)
    ON core_wallet.affiliate_claims TO :"runtime_role";
GRANT USAGE,SELECT ON SEQUENCE core_wallet.affiliate_claims_id_seq TO :"runtime_role";
-- END affiliate-claims runtime grants
-- BEGIN wallet-topup-history runtime grants
-- Self top-up history reads only the owner-imported immutable receipt columns.
GRANT USAGE ON SCHEMA core_migration TO :"runtime_role";
GRANT SELECT(migration_id, manifest) ON core_migration.import_runs TO :"runtime_role";
-- END wallet-topup-history runtime grants
-- BEGIN account-security runtime grants
GRANT USAGE ON SCHEMA core_passkeys,core_account_lifecycle TO :"runtime_role";
GRANT SELECT,INSERT(user_id) ON core_passkeys.user_handles TO :"runtime_role";
GRANT SELECT,INSERT(user_id,credential_id,passkey,name),UPDATE(passkey,revision,last_used_at,revoked_at)
    ON core_passkeys.credentials TO :"runtime_role";
GRANT SELECT,DELETE,INSERT(digest,binding_digest,purpose,user_id,user_version,sid,state)
    ON core_passkeys.flows TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_passkeys.credentials_id_seq TO :"runtime_role";
GRANT SELECT,INSERT(user_id,account_id,credential_id,previous_auth_version,operation_digest)
    ON core_account_lifecycle.closures TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_account_lifecycle.wallet_is_empty(bigint) TO :"runtime_role";
-- Closure only inspects pending financial obligations; it cannot mutate them.
GRANT USAGE ON SCHEMA core_charging,core_commerce,core_payments,core_wallet TO :"runtime_role";
GRANT SELECT ON core_charging.subscriptions,core_commerce.orders,core_payments.intents,
    core_payments.refund_holds,core_payments.blocked_refunds,core_wallet.transfers TO :"runtime_role";
GRANT USAGE ON SCHEMA core_account_links TO :"runtime_role";
GRANT SELECT,INSERT(issuer,subject,user_id,revoked_at),UPDATE(revision,revoked_at)
    ON core_account_links.oauth_states TO :"runtime_role";
GRANT SELECT,DELETE,INSERT(state_digest,issuer,binding_digest,user_id,user_version,sid)
    ON core_account_links.bind_flows TO :"runtime_role";
-- BEGIN account-appeals runtime grants
GRANT USAGE ON SCHEMA core_account_appeals TO :"runtime_role";
GRANT SELECT,INSERT ON core_account_appeals.requests TO :"runtime_role";
GRANT UPDATE(status,admin_note,reviewed_by,reviewed_at,revision)
    ON core_account_appeals.requests TO :"runtime_role";
GRANT SELECT,INSERT,DELETE ON core_account_appeals.flows TO :"runtime_role";
GRANT UPDATE(request_id) ON core_account_appeals.flows TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_account_appeals.requests_id_seq TO :"runtime_role";
-- END account-appeals runtime grants
-- END account-security runtime grants
GRANT USAGE ON SCHEMA core_telegram_auth TO :"runtime_role";
GRANT SELECT ON core_telegram_auth.bindings, core_telegram_auth.flows,
    core_telegram_auth.assertions TO :"runtime_role";
GRANT INSERT(subject,user_id), UPDATE(revoked_at) ON core_telegram_auth.bindings TO :"runtime_role";
GRANT INSERT(token_digest,purpose,binding_digest,user_id,user_version,sid), UPDATE(consumed_at), DELETE
    ON core_telegram_auth.flows TO :"runtime_role";
GRANT INSERT(digest), DELETE ON core_telegram_auth.assertions TO :"runtime_role";
-- Legacy Web identity manages budgets, not model requests or reservation holds.
-- Without an enabled model gateway, its catalogue uses only these projections.
GRANT USAGE ON SCHEMA public TO :"runtime_role";
GRANT SELECT ON public.routing_active_release, public.routing_groups,
    public.routing_routes TO :"runtime_role";
GRANT USAGE ON SCHEMA core_charging TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE ON core_charging.budgets TO :"runtime_role";
GRANT SELECT, INSERT ON core_charging.policy_events TO :"runtime_role";
GRANT SELECT ON core_charging.requests, core_charging.external_consumption,
    core_charging.budget_opening_consumption TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_charging.budgets_id_seq,
    core_charging.policy_events_id_seq TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_charging.committed_credits(text,bigint,bigint,bigint)
    TO :"runtime_role";
\endif

\if :enable_models
GRANT USAGE ON SCHEMA core_model TO :"runtime_role";
GRANT EXECUTE ON FUNCTION
    core_model.checkpoint_output(text,bytea,bigint,bytea,bigint,jsonb,boolean),
    core_model.completed_streams_after(integer,text) TO :"runtime_role";
GRANT EXECUTE ON FUNCTION
 core_model.resolve_continuation(text,text),
 core_model.record_continuation(text,bytea,text,text,text,bytea,bigint),
 core_model.activate_continuation(text),
 core_model.activate_continuations_after(integer,text) TO :"runtime_role";
\endif

\if :enable_images
-- Separate opt-in: ordinary model grants cannot create image operations or receipts.
GRANT USAGE ON SCHEMA core_image, core_tool_market TO :"runtime_role";
GRANT SELECT,INSERT,UPDATE(state,confirmed_at,confirmation_digest,confirmation_sid,charge_id,output,output_digest,image_usage,settled_credits)
    ON core_image.operations TO :"runtime_role";
GRANT INSERT(image_operation_id),UPDATE(image_usage) ON core_charging.requests TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_image.valid_output(jsonb),
    core_image.native_counter(jsonb,numeric),
    core_image.native_reservation(jsonb,jsonb),
    core_image.valid_native_tokens(jsonb),
    core_image.valid_native_usage(jsonb),
    core_image.valid_image_usage(jsonb),
    core_tool_market.lock_builtin_context(text) TO :"runtime_role";
-- Only inspect the installer-bound original drawing call; no marketplace mutation.
GRANT SELECT ON core_tool_market.credit_calls,core_tool_market.credit_consents,
    core_tool_market.credit_quotes,core_tool_market.credit_builtin_bindings TO :"runtime_role";
\endif

\if :enable_commerce
GRANT USAGE ON SCHEMA core_commerce TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (can_spend) ON core_commerce.key_scopes TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (state, settlement_journal_id, revision, delivery_reference)
    ON core_commerce.orders TO :"runtime_role";
GRANT SELECT, INSERT ON core_commerce.operations TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_commerce.orders_id_seq TO :"runtime_role";
-- Partial refunds share the original commerce authority boundary.
GRANT SELECT,INSERT ON core_commerce.refund_operations TO :"runtime_role";
GRANT SELECT ON core_commerce.refund_totals TO :"runtime_role";
GRANT INSERT(order_id) ON core_commerce.refund_totals TO :"runtime_role";
GRANT UPDATE(refunded_units,refunded_native,retired_quantity,quantity_basis,quantity_native,revision)
 ON core_commerce.refund_totals TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_commerce.post_refund_delta(BIGINT,TEXT,JSONB,BIGINT,BIGINT,BOOLEAN) TO :"runtime_role";
-- Historical refund authorizations are imported only by the installation owner.
-- Root coordinates registration/upgrade and startup ACL checks. No table or
-- column writes: the owner imports grants; only the closed function moves money.
REVOKE INSERT,UPDATE,DELETE,TRUNCATE ON core_commerce.legacy_refund_grants,core_commerce.legacy_refund_operations FROM :"runtime_role";
GRANT SELECT ON core_commerce.legacy_refund_grants,core_commerce.legacy_refund_operations TO :"runtime_role";
REVOKE ALL ON FUNCTION core_commerce.import_legacy_refund_grant(JSONB) FROM :"runtime_role";
GRANT EXECUTE ON FUNCTION core_commerce.finalize_legacy_refund(JSONB,BYTEA,BIGINT,BIGINT) TO :"runtime_role";
\endif
\if :enable_support_projection
-- Customer summaries need only seller-bound reads, never a commerce writer.
GRANT USAGE ON SCHEMA core_commerce TO :"runtime_role";
GRANT SELECT ON core_commerce.orders TO :"runtime_role";
\endif

\if :enable_payments
GRANT USAGE ON SCHEMA core_payments TO :"runtime_role";
GRANT SELECT ON core_payments.legacy_bases TO :"runtime_role";
GRANT SELECT ON core_payments.legacy_discount_consumptions TO :"runtime_role";
GRANT SELECT, INSERT ON core_payments.legacy_proofs,
    core_payments.provider_identifiers,core_payments.legacy_applications TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE ON core_payments.intents,
    core_payments.refund_holds TO :"runtime_role";
GRANT SELECT, INSERT ON core_payments.receipts, core_payments.provider_events,
    core_payments.provider_refunds, core_payments.blocked_refunds,
    core_payments.accepted_proofs, core_payments.refund_dispatches,
    core_payments.refund_dispatch_bindings TO :"runtime_role";
GRANT USAGE, SELECT ON SEQUENCE core_payments.intents_id_seq TO :"runtime_role";
-- BEGIN payment-discounts runtime grants
GRANT SELECT,INSERT,UPDATE ON core_payments.discount_codes,core_payments.discount_reservations TO :"runtime_role";
GRANT USAGE,SELECT ON SEQUENCE core_payments.discount_codes_id_seq TO :"runtime_role";
GRANT USAGE ON SCHEMA core_promotions TO :"runtime_role";
GRANT SELECT ON core_payments.legacy_discount_bases,core_payments.legacy_discount_holds,
    core_payments.legacy_discount_owners,core_payments.legacy_discount_hold_state,
    core_payments.discount_code_usage,core_billing.legacy_pending_liabilities,
    core_billing.legacy_pending_liability_receipts,core_promotions.legacy_red_packet_items,
    core_promotions.legacy_red_packet_claim_links,core_promotions.red_packet_claims TO :"runtime_role";
-- END payment-discounts runtime grants
-- BEGIN payment-discount-management runtime grants
-- Runtime appends management facts; no deletion, rewriting or extension access.
GRANT SELECT,INSERT ON core_payments.discount_code_tombstones,core_payments.discount_management_batches TO :"runtime_role";
-- Read only the owner restriction needed by coupon consumption.
GRANT USAGE ON SCHEMA core_weekly,core_payments TO :"runtime_role";
GRANT SELECT(code_id,user_id) ON core_weekly.weekly_discounts TO :"runtime_role";
GRANT SELECT ON core_payments.weekly_discount_owners TO :"runtime_role";
-- END payment-discount-management runtime grants
\endif
\if :enable_humangrant
GRANT USAGE ON SCHEMA core_humangrant TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE, DELETE ON core_humangrant.human_grant_records TO :"runtime_role";
GRANT SELECT, UPDATE (revision) ON core_humangrant.human_grant_gate TO :"runtime_role";
\endif
\if :enable_assistant_tools
GRANT USAGE ON SCHEMA core_assistant_tools,core_payments,core_humangrant TO :"runtime_role";
GRANT SELECT,UPDATE(revision) ON core_humangrant.human_grant_gate TO :"runtime_role";
GRANT SELECT ON core_payments.intents,core_payments.accepted_proofs,core_payments.refund_holds,core_payments.blocked_refunds TO :"runtime_role";
GRANT SELECT,INSERT ON core_assistant_tools.confirmations TO :"runtime_role";
GRANT UPDATE(nonce_sha256,state,confirmed_at,execution_receipt,execution_sha256,executed_at) ON core_assistant_tools.confirmations TO :"runtime_role";
GRANT SELECT,INSERT ON core_assistant_tools.key_creation_cards TO :"runtime_role";
GRANT UPDATE(nonce_sha256,ciphertext,consumed_at) ON core_assistant_tools.key_creation_cards TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_assistant_tools.market_confirmation_bound(TEXT) TO :"runtime_role";
-- BEGIN assistant-weekly browser runtime grants
-- Read only the owner restriction needed by coupon consumption.
GRANT USAGE ON SCHEMA core_weekly,core_payments TO :"runtime_role";
GRANT SELECT(code_id,user_id) ON core_weekly.weekly_discounts TO :"runtime_role";
GRANT SELECT ON core_payments.weekly_discount_owners TO :"runtime_role";
-- Browser claim can refresh a nonce and invoke bounded coupon issuance.
GRANT USAGE ON SCHEMA core_weekly,core_payments TO :"runtime_role";
GRANT SELECT ON core_weekly.weekly_discounts,core_weekly.weekly_discount_policy TO :"runtime_role";
GRANT UPDATE(claim_nonce_sha256,claim_nonce_expires_at)
    ON core_weekly.weekly_discounts TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_weekly.lock_weekly_discount_policy(),
    core_weekly.claim_weekly_discount_code(TEXT,TEXT),
    core_weekly.claimed_weekly_discount_code(TEXT,BIGINT,BIGINT) TO :"runtime_role";
-- END assistant-weekly browser runtime grants
\endif
\if :enable_assistant
GRANT USAGE ON SCHEMA core_assistant TO :"runtime_role";
GRANT SELECT, INSERT ON core_assistant.conversations TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (revoked) ON core_assistant.grants TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (answer_text,completed_at,gift_receipt,gift_tool_id,gift_response_sha256) ON core_assistant.operations TO :"runtime_role";
GRANT USAGE, SELECT ON SEQUENCE core_assistant.operations_position_seq TO :"runtime_role";
-- Fresh agent charge guards also classify legacy text reservations. Read-only
-- dependencies do not authorize creating or updating an agent turn.
GRANT SELECT ON core_assistant.agent_turns,core_assistant.agent_rounds TO :"runtime_role";
GRANT SELECT, INSERT ON core_gift.decisions, core_gift.registration_profiles,
    core_gift.fingerprints TO :"runtime_role";
GRANT UPDATE (claimed_at,ledger_journal_id) ON core_gift.decisions TO :"runtime_role";
GRANT UPDATE (observed_at) ON core_gift.registration_profiles TO :"runtime_role";
GRANT DELETE ON core_gift.fingerprints TO :"runtime_role";
GRANT USAGE, SELECT ON SEQUENCE core_gift.fingerprints_id_seq TO :"runtime_role";
\endif
\if :enable_assistant_agent
-- BEGIN assistant-agent runtime grants
GRANT USAGE ON SCHEMA core_assistant TO :"runtime_role";
GRANT SELECT,INSERT ON core_assistant.agent_turns,core_assistant.agent_rounds,
    core_assistant.agent_tool_operations,core_assistant.agent_tool_observations TO :"runtime_role";
GRANT UPDATE(phase,revision,final_text,loaded_tools) ON core_assistant.agent_turns TO :"runtime_role";
GRANT UPDATE(state,provider_response_json,provider_response_sha256) ON core_assistant.agent_rounds TO :"runtime_role";
GRANT UPDATE(state,claim_key,result_json,result_sha256,domain_receipt_id)
    ON core_assistant.agent_tool_operations TO :"runtime_role";
GRANT USAGE,SELECT ON SEQUENCE core_assistant.operations_position_seq,
    core_assistant.agent_tool_observations_position_seq TO :"runtime_role";
-- The worker may insert native decisions; origin and claim columns are excluded.
GRANT USAGE ON SCHEMA core_weekly TO :"runtime_role";
GRANT SELECT ON core_weekly.weekly_discounts,core_weekly.weekly_discount_policy TO :"runtime_role";
GRANT INSERT(id,user_id,account_id,week_start,status,discount_percent,reason,conversation_id,operation_id,credential_id,auth_version,web_session_sid,created_at)
    ON core_weekly.weekly_discounts TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_weekly.lock_weekly_discount_policy() TO :"runtime_role";
-- END assistant-agent runtime grants
\endif
\if :enable_tool_market
-- Closed fixed-price escrow uses shared budgets, without model writer grants.
GRANT USAGE ON SCHEMA core_tool_market, core_charging TO :"runtime_role";
GRANT SELECT ON core_tool_market.publishers TO :"runtime_role";
GRANT SELECT, INSERT ON core_tool_market.quotes TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (revoked,used_calls,used_amount) ON core_tool_market.approvals TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE (receipt,result_hash) ON core_tool_market.calls TO :"runtime_role";
-- BEGIN tool-market-credit runtime grants
-- Explicit installer-only complement to enable_tool_market. Canonical CREDIT v2
-- must already be installed. Runtime owns no schema, policy seed or code binding.
GRANT SELECT,UPDATE(version,platform_account_id,platform_user_id,enabled,fee_bps,updated_by,updated_at) ON core_tool_market.credit_policy TO :"runtime_role";
GRANT SELECT,INSERT(id,seller_user_id,seller_account_id,platform_account_id,fee_bps,policy_version,snapshot,ceiling_credits),UPDATE(approved,suspended,visibility,approved_by,approved_at) ON core_tool_market.credit_quotes TO :"runtime_role";
GRANT SELECT ON core_tool_market.credit_builtin_bindings,core_tool_market.credit_result_contracts TO :"runtime_role";
GRANT SELECT,INSERT,UPDATE(revoked_at,reserved_calls,successful_calls,reserved_credits,spent_credits) ON core_tool_market.credit_consents TO :"runtime_role";
GRANT SELECT,INSERT,UPDATE(request,limit_credits,reserved_credits,spent_credits) ON core_tool_market.credit_budgets TO :"runtime_role";
GRANT SELECT,INSERT,UPDATE(revoked_at) ON core_tool_market.credit_tokens TO :"runtime_role";
GRANT SELECT,INSERT ON core_tool_market.credit_access_operations,core_tool_market.credit_supplier_receipts,core_tool_market.credit_fixed_witness_receipts TO :"runtime_role";
GRANT SELECT,INSERT,UPDATE(state,dispatch_id,result_digest,usage,receipt,settlement_journal_id,started_at,finished_at) ON core_tool_market.credit_calls TO :"runtime_role";
GRANT SELECT,INSERT,UPDATE(active_version_id,paused,deleted,suspended,revision,updated_by,updated_at) ON core_tool_market.credit_services TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_tool_market.lock_builtin_context(TEXT) TO :"runtime_role";
-- END tool-market-credit runtime grants
GRANT SELECT ON core_charging.budgets, core_charging.subscriptions,
    core_charging.requests, core_charging.external_consumption,
    core_charging.budget_opening_consumption, core_charging.subscription_opening_consumption TO :"runtime_role";
GRANT INSERT, UPDATE (refunded) ON core_charging.external_consumption TO :"runtime_role";
GRANT INSERT ON core_charging.budget_checks TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_charging.period_window(text,bigint,bigint,bigint),
    core_charging.subscription_window(bigint,bigint),
    core_charging.committed_credits(text,bigint,bigint,bigint) TO :"runtime_role";
-- BEGIN subscription-reset charging runtime grants
GRANT USAGE ON SCHEMA core_subscriptions TO :"runtime_role";
GRANT SELECT ON core_subscriptions.reset_events TO :"runtime_role";
GRANT SELECT,INSERT ON core_charging.subscription_request_resets TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_charging.subscription_base_window(bigint,bigint),
    core_charging.subscription_consumption(bigint,bigint,text) TO :"runtime_role";
-- END subscription-reset charging runtime grants

\endif
\if :enable_market_oauth
-- Explicit opt-in; this grant authorizes only the market resource issuer.
GRANT USAGE ON SCHEMA core_market_oauth TO :"runtime_role";
GRANT SELECT,INSERT ON core_market_oauth.clients,core_market_oauth.requests,
    core_market_oauth.families,core_market_oauth.codes,core_market_oauth.tokens TO :"runtime_role";
GRANT UPDATE(revoked_at) ON core_market_oauth.clients,core_market_oauth.families TO :"runtime_role";
GRANT UPDATE(consumed_at) ON core_market_oauth.requests,core_market_oauth.codes,
    core_market_oauth.tokens TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_market_oauth.scope_set(text[]) TO :"runtime_role";
\endif
\if :enable_wallet
-- Immutable payer, original amount/key and receipt lineage stay installer-owned.
GRANT USAGE ON SCHEMA core_wallet TO :"runtime_role";
GRANT SELECT ON core_wallet.legacy_transfer_history TO :"runtime_role";
GRANT SELECT,INSERT ON core_wallet.transfers TO :"runtime_role";
GRANT UPDATE(state,hold_journal,final_journal,recipient_user,confirmed_at,finished_at,
    confirmation_digest,confirmation_sid,confirmation_kind,confirmation_expires)
    ON core_wallet.transfers TO :"runtime_role";
GRANT USAGE,SELECT ON SEQUENCE core_wallet.transfers_id_seq TO :"runtime_role";
\endif
\if :enable_bounties
-- Policy changes and original operation receipts are never runtime updates.
-- Bounty budget checks do not require model request/stream write authority.
GRANT USAGE ON SCHEMA core_charging TO :"runtime_role";
GRANT SELECT ON core_charging.budgets,core_charging.requests,
    core_charging.external_consumption,core_charging.budget_opening_consumption TO :"runtime_role";
-- PostgreSQL FOR SHARE needs one UPDATE column; no budget limit/source is writable.
GRANT UPDATE(revision) ON core_charging.budgets TO :"runtime_role";
GRANT INSERT,UPDATE(refunded) ON core_charging.external_consumption TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_charging.period_window(text,bigint,bigint,bigint),
    core_charging.committed_credits(text,bigint,bigint,bigint) TO :"runtime_role";
GRANT USAGE ON SCHEMA core_bounties TO :"runtime_role";
GRANT SELECT ON core_bounties.policy TO :"runtime_role";
GRANT SELECT,INSERT,UPDATE(body) ON core_bounties.projects TO :"runtime_role";
GRANT SELECT,INSERT(id,actor,credential,request,expires,policy),UPDATE(approved,csrf,browser_sid)
    ON core_bounties.confirmations TO :"runtime_role";
GRANT SELECT,INSERT ON core_bounties.operations TO :"runtime_role";
\endif
\if :enable_community
-- Community read service: aggregate reads of settled requests; history and
-- identity profile reads are granted above. No writes.
-- Display-rate reads need only the option key/value columns.
GRANT USAGE ON SCHEMA core_console TO :"runtime_role";
GRANT SELECT(key,value) ON core_console.options TO :"runtime_role";
GRANT USAGE ON SCHEMA core_charging TO :"runtime_role";
GRANT SELECT ON core_charging.requests TO :"runtime_role";
-- Cash projections verify accepted provider evidence; they never settle payments.
GRANT USAGE ON SCHEMA core_payments, core_migration TO :"runtime_role";
GRANT SELECT ON core_payments.intents, core_payments.receipts, core_payments.accepted_proofs,
    core_payments.provider_events, core_payments.provider_refunds TO :"runtime_role";
GRANT SELECT(source_archive_sha256, manifest) ON core_migration.import_runs TO :"runtime_role";
-- Connection milestones use grant creation metadata, never OAuth token material.
GRANT USAGE ON SCHEMA core_oauth, core_market_oauth TO :"runtime_role";
GRANT SELECT(user_id,created_at,issuance_kind) ON core_oauth.families TO :"runtime_role";
GRANT SELECT(user_id,created_at) ON core_market_oauth.families TO :"runtime_role";
-- Retained connection observations and target binding only; no import authority.
GRANT SELECT(document,mapping,native_credential_floor,snapshot_observed_at,
    target_database,target_database_oid,target_nonce)
    ON core_history.connection_snapshot TO :"runtime_role";
-- Current cutover classification reads committed IDs, never private receipts.
GRANT SELECT(document,mapping,snapshot_observed_at,
    target_database,target_database_oid,target_nonce)
    ON core_history.current_connection_snapshot TO :"runtime_role";
GRANT SELECT(target_credential_id)
    ON core_history.current_connection_credential_map TO :"runtime_role";
\endif
\if :enable_federated_auth
-- Federated login state and provider secrets remain Core-only.
GRANT USAGE ON SCHEMA core_federated_auth TO :"runtime_role";
GRANT SELECT ON core_federated_auth.providers, core_federated_auth.identities,
    core_federated_auth.flows, core_federated_auth.assertions, core_federated_auth.operations TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_federated_auth.providers_id_seq TO :"runtime_role";
GRANT INSERT (kind, slug, name, icon, enabled, configuration, secret_context, secret_key_id, sealed_secret) ON core_federated_auth.providers TO :"runtime_role";
GRANT UPDATE (slug, name, icon, enabled, configuration, secret_key_id, sealed_secret, revision, updated_at, deleted_at) ON core_federated_auth.providers TO :"runtime_role";
GRANT INSERT (provider_id, subject, subject_digest, user_id) ON core_federated_auth.identities TO :"runtime_role";
GRANT UPDATE (revision, revoked_at) ON core_federated_auth.identities TO :"runtime_role";
GRANT INSERT (digest, provider_id, provider_revision, purpose, binding_digest, nonce_digest, pkce_verifier, user_id, user_version, sid, accepted_legal, affiliate) ON core_federated_auth.flows TO :"runtime_role";
GRANT UPDATE (consumed_at) ON core_federated_auth.flows TO :"runtime_role";
GRANT INSERT (digest) ON core_federated_auth.assertions TO :"runtime_role";
GRANT INSERT (actor_user_id, operation_key, sid, request_digest, action, provider_id, provider_revision) ON core_federated_auth.operations TO :"runtime_role";
GRANT DELETE ON core_federated_auth.flows, core_federated_auth.assertions TO :"runtime_role";
\endif
\if :{?enable_checkins}
\else
\set enable_checkins false
\endif
\if :enable_checkins
-- BEGIN checkins runtime grants
GRANT USAGE ON SCHEMA core_checkins TO :"runtime_role";
GRANT SELECT ON core_checkins.policy_revisions,core_checkins.active_policy TO :"runtime_role";
GRANT SELECT,INSERT ON core_checkins.days,core_checkins.claim_commands TO :"runtime_role";
-- END checkins runtime grants
\endif
-- BEGIN personal-tokens runtime grants
\if :enable_web_identity
GRANT USAGE ON SCHEMA core_personal_tokens TO :"runtime_role";
GRANT SELECT, INSERT, UPDATE ON core_personal_tokens.tokens TO :"runtime_role";
\endif
-- END personal-tokens runtime grants
-- BEGIN oidc runtime grants
\if :{?enable_oidc}
\else
\set enable_oidc false
\endif
\if :enable_oidc
GRANT USAGE ON SCHEMA core_oidc TO :"runtime_role";
GRANT SELECT,INSERT ON core_oidc.authorization_requests,core_oidc.families,core_oidc.tokens TO :"runtime_role";
\endif
-- END oidc runtime grants
-- BEGIN OAuth client registry runtime grants
SELECT to_regclass('core_oauth_registry.clients') IS NOT NULL AS has_oauth_client_registry \gset
\if :has_oauth_client_registry
GRANT USAGE ON SCHEMA core_oauth_registry TO :"runtime_role";
GRANT SELECT,INSERT ON core_oauth_registry.clients TO :"runtime_role";
GRANT UPDATE (disabled_at,disabled_by) ON core_oauth_registry.clients TO :"runtime_role";
\endif
-- END OAuth client registry runtime grants
-- BEGIN legacy-gift continuation runtime grants
-- Immutable source authority is installed only by the fenced owner procedure.
GRANT SELECT ON core_gift.legacy_installations,core_gift.legacy_bindings,
 core_gift.legacy_decisions,core_gift.legacy_risk_memories,core_gift.legacy_imports TO :"runtime_role";
GRANT SELECT,INSERT ON core_gift.legacy_profiles,core_gift.legacy_fingerprints,core_gift.legacy_claims TO :"runtime_role";
GRANT UPDATE(identity_hash,network_hash,observed_at) ON core_gift.legacy_profiles TO :"runtime_role";
GRANT DELETE ON core_gift.legacy_fingerprints TO :"runtime_role";
GRANT USAGE ON SEQUENCE core_gift.legacy_fingerprints_id_seq TO :"runtime_role";
GRANT EXECUTE ON FUNCTION core_gift.legacy_oauth_subject(bigint,text) TO :"runtime_role";
-- END legacy-gift continuation runtime grants
-- Git store authority is an explicit grant, disabled by default.
\if :{?enable_git_store}
\else
\set enable_git_store false
\endif
\if :enable_git_store
-- Run as owner after the explicit Git store component installation/upgrade.
GRANT USAGE ON SCHEMA core_gitstore TO :"runtime_role";
GRANT SELECT,INSERT ON core_gitstore.quotes,core_gitstore.merchant_versions,
    core_gitstore.merchant_heads,core_gitstore.orders,core_gitstore.payment_bases,
    core_gitstore.rejections TO :"runtime_role";
GRANT UPDATE(revision,config_revision,enabled) ON core_gitstore.merchant_heads TO :"runtime_role";
GRANT UPDATE(state,payment_receipt,settlement_receipt,delivery_reference) ON core_gitstore.orders TO :"runtime_role";
REVOKE ALL ON core_meta.git_store_upgrades FROM :"runtime_role";
\endif
COMMIT;
