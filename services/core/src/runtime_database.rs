//! Read-only startup verification of the runtime role's database authority.
//! Install/import owners must never be used by the network-facing process.
use sqlx::{PgConnection, PgPool};
use std::fmt;
mod account_security;
mod assistant_agent;
mod channel_accounting;
mod channel_observations;
mod channel_projection;
mod checkin_challenges;
mod checkins;
mod federated_auth;
mod legacy_affiliate_aliases;
mod legacy_discount_packet;
mod legacy_gifts;
mod managed_applications;
mod operations;
mod personal_tokens;
mod product_features;
mod route_runtime;
mod subscription_resets;
mod telegram;
mod tool_market_credit;
mod trust_policy;
mod weekly_discounts;

#[derive(Clone, Copy, Default)]
pub struct RequiredCapabilities {
    pub models: bool,
    pub images: bool,
    pub events: bool,
    pub payments: bool,
    pub console: bool,
    pub commerce: bool,
    pub directory_ads: bool,
    pub assistant: bool,
    pub assistant_agent: bool,
    pub assistant_tools: bool,
    pub tool_market: bool,
    pub web_identity: bool,
    pub oauth2: bool,
    pub managed_applications: bool,
    pub market_oauth: bool,
    pub wallet: bool,
    pub bounties: bool,
    pub community: bool,
    pub ssmcp_relay: bool,
    pub federated_auth: bool,
    pub checkins: bool,
    pub checkin_rewards: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeDatabaseError {
    UnsafePrivileges,
    MissingPrivileges,
    Unavailable,
}
impl fmt::Display for RuntimeDatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsafePrivileges => "core runtime database authority is unsafe",
            Self::MissingPrivileges => "core runtime database authority is incomplete",
            Self::Unavailable => "core runtime database authority could not be verified",
        })
    }
}
impl std::error::Error for RuntimeDatabaseError {}
impl From<sqlx::Error> for RuntimeDatabaseError {
    fn from(_: sqlx::Error) -> Self {
        Self::Unavailable
    }
}

/// No DDL or probe writes: inspect effective privileges, including inherited and
/// SET ROLE paths. PostgreSQL 18 pg_has_role(...,'SET') accounts for membership
/// SET options rather than assuming every membership allows impersonation.
// @mark deployment.database-authority role=authority
pub async fn check(
    pool: &PgPool,
    required: RequiredCapabilities,
) -> Result<(), RuntimeDatabaseError> {
    let mut transaction = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *transaction)
        .await?;
    sqlx::query("SET LOCAL statement_timeout='1500ms'")
        .execute(&mut *transaction)
        .await?;
    check_connection(&mut transaction, required).await?;
    transaction.commit().await?;
    Ok(())
}

/// The caller must provide its read-only transaction. This is the same SQL
/// authority check used by the public startup wrapper, without another pool/TX.
pub(crate) async fn check_connection(
    connection: &mut PgConnection,
    required: RequiredCapabilities,
) -> Result<(), RuntimeDatabaseError> {
    if required.community {
        let complete: bool = sqlx::query_scalar("SELECT has_schema_privilege('core_charging','USAGE') AND has_table_privilege('core_charging.requests','SELECT') AND has_schema_privilege('core_payments','USAGE') AND has_table_privilege('core_payments.receipts','SELECT') AND has_table_privilege('core_payments.accepted_proofs','SELECT') AND has_table_privilege('core_payments.provider_events','SELECT') AND has_table_privilege('core_payments.provider_refunds','SELECT') AND has_table_privilege('core_payments.intents','SELECT') AND has_schema_privilege('core_migration','USAGE') AND has_column_privilege('core_migration.import_runs','source_archive_sha256','SELECT') AND has_column_privilege('core_migration.import_runs','manifest','SELECT') AND has_schema_privilege('core_console','USAGE') AND has_column_privilege('core_console.options','key','SELECT') AND has_column_privilege('core_console.options','value','SELECT')")
            .fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
        let connections: bool = sqlx::query_scalar(
            r#"
            SELECT has_schema_privilege('core_oauth','USAGE')
            AND has_schema_privilege('core_market_oauth','USAGE')
            AND NOT EXISTS(SELECT FROM (VALUES
                ('core_oauth.families','user_id'),
                ('core_oauth.families','created_at'),
                ('core_oauth.families','issuance_kind'),
                ('core_market_oauth.families','user_id'),
                ('core_market_oauth.families','created_at'),
                ('core_history.connection_snapshot','document'),
                ('core_history.connection_snapshot','mapping'),
                ('core_history.connection_snapshot','native_credential_floor'),
                ('core_history.connection_snapshot','snapshot_observed_at'),
                ('core_history.connection_snapshot','target_database'),
                ('core_history.connection_snapshot','target_database_oid'),
                ('core_history.connection_snapshot','target_nonce')) needed(relation,column_name)
                WHERE NOT has_column_privilege(relation,column_name,'SELECT'))
        "#,
        )
        .fetch_one(&mut *connection)
        .await?;
        if !connections {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
        let current_tables: i64 = sqlx::query_scalar(
            "SELECT count(*)::bigint FROM pg_catalog.pg_class c
             JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
             WHERE n.nspname='core_history'
               AND c.relname IN ('current_connection_snapshot','current_connection_credential_map')",
        )
        .fetch_one(&mut *connection)
        .await?;
        if current_tables != 0 {
            if current_tables != 2 {
                return Err(RuntimeDatabaseError::MissingPrivileges);
            }
            let current_readable: bool = sqlx::query_scalar(
                "SELECT NOT EXISTS(SELECT FROM (VALUES
                 ('core_history.current_connection_snapshot','document'),
                 ('core_history.current_connection_snapshot','mapping'),
                 ('core_history.current_connection_snapshot','snapshot_observed_at'),
                 ('core_history.current_connection_snapshot','target_database'),
                 ('core_history.current_connection_snapshot','target_database_oid'),
                 ('core_history.current_connection_snapshot','target_nonce'),
                 ('core_history.current_connection_credential_map','target_credential_id'))
                 needed(relation,column_name)
                 WHERE NOT has_column_privilege(relation,column_name,'SELECT'))",
            )
            .fetch_one(&mut *connection)
            .await?;
            if !current_readable {
                return Err(RuntimeDatabaseError::MissingPrivileges);
            }
        }
    }
    let unsafe_role: bool = sqlx::query_scalar(r#"
        SELECT current_user<>session_user
        OR has_parameter_privilege(current_user,'session_replication_role','SET')
        OR has_parameter_privilege(session_user,'session_replication_role','SET')
        OR EXISTS(SELECT FROM pg_roles r WHERE r.rolname<>current_user AND (
          pg_has_role(current_user,r.oid,'SET') OR pg_has_role(session_user,r.oid,'SET')
          OR pg_has_role(current_user,r.oid,'MEMBER WITH ADMIN OPTION') OR pg_has_role(session_user,r.oid,'MEMBER WITH ADMIN OPTION')))
        OR EXISTS(SELECT FROM pg_roles r
          WHERE (r.rolsuper OR r.rolbypassrls OR r.rolcreaterole OR r.rolcreatedb OR r.rolreplication
            OR r.rolname IN ('pg_read_server_files','pg_write_server_files','pg_execute_server_program','pg_read_all_data','pg_write_all_data'))
          AND (r.rolname IN (current_user,session_user) OR pg_has_role(current_user,r.oid,'USAGE') OR pg_has_role(session_user,r.oid,'SET')
            OR pg_has_role(current_user,r.oid,'MEMBER WITH ADMIN OPTION') OR pg_has_role(session_user,r.oid,'MEMBER WITH ADMIN OPTION')))
        OR has_database_privilege(current_database(),'CREATE,TEMP')
        OR EXISTS(SELECT FROM pg_namespace n WHERE n.nspname NOT IN ('pg_catalog','information_schema')
          AND left(n.nspname,3)<>'pg_' AND has_schema_privilege(n.oid,'CREATE'))
        OR EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
          WHERE c.relkind IN ('r','p','v','f') AND n.nspname NOT IN ('pg_catalog','information_schema')
            AND left(n.nspname,3)<>'pg_' AND has_table_privilege(c.oid,'TRIGGER'))
        OR EXISTS(SELECT FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace
          WHERE p.prosecdef AND n.nspname NOT IN ('pg_catalog','information_schema')
            AND left(n.nspname,3)<>'pg_' AND (
              NOT ('search_path=pg_catalog'=ANY(coalesce(p.proconfig,'{}'::text[])))
              OR EXISTS(SELECT FROM aclexplode(coalesce(p.proacl,acldefault('f',p.proowner))) a
                WHERE a.grantee=0 AND a.privilege_type='EXECUTE')))
        OR EXISTS(WITH owners AS (
          SELECT datdba AS owner FROM pg_database WHERE datname=current_database()
          UNION SELECT nspowner FROM pg_namespace WHERE nspname NOT IN ('pg_catalog','information_schema') AND left(nspname,3)<>'pg_'
          UNION SELECT c.relowner FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
            WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND left(n.nspname,3)<>'pg_'
          UNION SELECT p.proowner FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace
            WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND left(n.nspname,3)<>'pg_'
          UNION SELECT t.typowner FROM pg_type t JOIN pg_namespace n ON n.oid=t.typnamespace
            WHERE n.nspname NOT IN ('pg_catalog','information_schema') AND left(n.nspname,3)<>'pg_'
        ) SELECT FROM owners o WHERE pg_has_role(current_user,o.owner,'USAGE') OR pg_has_role(session_user,o.owner,'SET')
          OR pg_has_role(current_user,o.owner,'MEMBER WITH ADMIN OPTION') OR pg_has_role(session_user,o.owner,'MEMBER WITH ADMIN OPTION'))
    "#).fetch_one(&mut *connection).await?;
    if unsafe_role {
        return Err(RuntimeDatabaseError::UnsafePrivileges);
    }

    let forbidden_write: bool = sqlx::query_scalar(r#"
        SELECT EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
          WHERE c.relkind IN ('r','p','v','m','f') AND (
            ((n.nspname IN ('core_meta','core_migration','core_model','core_history','core_trust_pricing','core_ssmcp_relay')
              OR (n.nspname='core_console' AND c.relname IN ('options','initialization'))
              OR (n.nspname='core_identity' AND c.relname IN ('developer_access','privileged_import_facts','permission_policies','permission_policy_rows','admin_activation_receipts'))
              OR (n.nspname='public' AND c.relname IN ('routing_active_release','routing_groups','routing_routes'))
              OR (n.nspname='core_charging' AND c.relname IN ('budget_opening_consumption','subscription_opening_consumption'))
              OR (n.nspname='core_billing' AND c.relname<>'account_policies')
              OR (n.nspname='core_tool_market' AND c.relname='publishers')
              OR (n.nspname='core_gift' AND c.relname IN ('policy','risk_key'))
              OR (n.nspname='core_bounties' AND c.relname='policy')
              OR (n.nspname='core_commerce' AND c.relname IN ('legacy_refund_grants','legacy_refund_operations'))
              OR (n.nspname='core_payments' AND c.relname='legacy_bases'))
             AND (has_table_privilege(c.oid,'INSERT,UPDATE,DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN')
               OR has_any_column_privilege(c.oid,'INSERT,UPDATE,REFERENCES')))
            OR (n.nspname='core_identity' AND c.relname='user_routing_groups'
              AND (has_table_privilege(c.oid,'INSERT,UPDATE,DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN')
                OR has_any_column_privilege(c.oid,'REFERENCES')
                OR EXISTS(SELECT FROM pg_attribute a WHERE a.attrelid=c.oid AND a.attnum>0 AND NOT a.attisdropped
                  AND ((a.attname NOT IN ('user_id','group_name','enabled','source_reference') AND has_column_privilege(c.oid,a.attname,'INSERT'))
                    OR (a.attname<>'enabled' AND has_column_privilege(c.oid,a.attname,'UPDATE'))))))
            OR ((n.nspname='core_console' AND c.relname='announcement_reads'
               OR n.nspname='core_payments' AND c.relname IN ('receipts','provider_events','provider_refunds','blocked_refunds','accepted_proofs','refund_dispatches','refund_dispatch_bindings','legacy_proofs','provider_identifiers','legacy_applications','discount_code_tombstones','discount_management_batches')
               OR n.nspname='core_charging' AND c.relname IN ('budget_checks','usage_events','refunds','policy_events','ledger_commands')
               OR n.nspname='core_identity' AND c.relname IN ('key_funding_rules','credential_grants','oauth_identities','audit','web_session_credentials','affiliate_codes','affiliate_registrations')
               OR n.nspname='core_commerce' AND c.relname IN ('operations','refund_operations')
               OR n.nspname='core_bounties' AND c.relname='operations'
               OR n.nspname='core_tool_market' AND c.relname='quotes'
               OR n.nspname='core_assistant' AND c.relname='conversations'
               OR n.nspname='core_gift' AND c.relname='qualifications'
               OR n.nspname='core_abuse' AND c.relname IN ('previews','operations','audit','registration_observations'))
              AND (has_table_privilege(c.oid,'UPDATE,DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN')
                OR has_any_column_privilege(c.oid,'UPDATE,REFERENCES')))
            OR (n.nspname IN ('core_charging','core_events','core_commerce','core_payments','core_tool_market','core_assistant','core_image','core_wallet','core_bounties')
              AND has_table_privilege(c.oid,'DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN'))
            OR (n.nspname='core_commerce' AND c.relname='refund_totals'
              AND (has_table_privilege(c.oid,'INSERT')
                OR EXISTS(SELECT FROM pg_attribute a WHERE a.attrelid=c.oid AND a.attnum>0 AND NOT a.attisdropped
                  AND a.attname<>'order_id' AND has_column_privilege(c.oid,a.attname,'INSERT'))))
            OR (n.nspname='core_wallet' AND c.relname='affiliate_claims'
              AND (has_table_privilege(c.oid,'INSERT,UPDATE') OR has_any_column_privilege(c.oid,'REFERENCES')
                OR EXISTS(SELECT FROM pg_attribute a WHERE a.attrelid=c.oid AND a.attnum>0 AND NOT a.attisdropped
                  AND a.attname NOT IN ('owner_user','account_id','session_id','amount','csrf_digest','expires_at')
                  AND has_column_privilege(c.oid,a.attname,'INSERT'))))
            OR (n.nspname='core_assistant' AND has_any_column_privilege(c.oid,'REFERENCES'))
            OR (n.nspname='core_gift' AND (has_table_privilege(c.oid,'TRUNCATE,TRIGGER,REFERENCES,MAINTAIN')
              OR has_any_column_privilege(c.oid,'REFERENCES')
              OR (c.relname NOT IN ('fingerprints','legacy_fingerprints') AND has_table_privilege(c.oid,'DELETE'))
              OR (c.relname='fingerprints' AND (has_table_privilege(c.oid,'UPDATE') OR has_any_column_privilege(c.oid,'UPDATE')))))
            OR (n.nspname='core_abuse' AND (has_table_privilege(c.oid,'TRUNCATE,TRIGGER,REFERENCES,MAINTAIN')
              OR (c.relname NOT IN ('model_counters','model_leases') AND has_table_privilege(c.oid,'DELETE'))
              OR (c.relname='settings' AND has_table_privilege(c.oid,'INSERT'))))
            OR (n.nspname='core_oauth' AND has_table_privilege(c.oid,'DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN'))
            OR (n.nspname='core_assistant_tools' AND (has_table_privilege(c.oid,'DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN') OR has_any_column_privilege(c.oid,'REFERENCES')))
            OR (n.nspname='core_market_oauth' AND has_table_privilege(c.oid,'DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN'))
            OR (n.nspname='core_meta' AND c.relname IN ('console_revisions','offline_upgrades','site_finance_upgrades','payment_gateway_upgrades','completion_upgrades','payment_discount_upgrades','payment_discount_management_upgrades','responses_continuity_upgrades','assistant_service_funding_upgrades','assistant_agent_gift_upgrades','current_connection_history_upgrades','assistant_confirmed_actions_upgrades','assistant_invitation_confirmation_upgrades')
              AND (has_table_privilege(c.oid,'SELECT') OR has_any_column_privilege(c.oid,'SELECT')))
            OR (n.nspname='core_history' AND c.relname IN ('current_connection_snapshot','current_connection_credential_map')
              AND EXISTS(SELECT FROM pg_catalog.pg_attribute a WHERE a.attrelid=c.oid AND a.attnum>0 AND NOT a.attisdropped
                AND NOT ((c.relname='current_connection_snapshot' AND a.attname IN ('document','mapping','snapshot_observed_at','target_database','target_database_oid','target_nonce'))
                  OR (c.relname='current_connection_credential_map' AND a.attname='target_credential_id'))
                AND has_column_privilege(c.oid,a.attnum,'SELECT')))
            OR (n.nspname='public' AND c.relname IN ('channel_release_bindings','channel_secret_revisions')
              AND (has_table_privilege(c.oid,'SELECT,INSERT,UPDATE,DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN')
                OR has_any_column_privilege(c.oid,'SELECT,INSERT,UPDATE,REFERENCES')))
            OR (n.nspname='core_oauth' AND c.relname IN ('contract','codes')
              AND (has_table_privilege(c.oid,'INSERT,UPDATE') OR has_any_column_privilege(c.oid,'INSERT,UPDATE')))
            OR (n.nspname='core_identity' AND c.relname IN ('session_authentication','email_addresses','email_challenges','email_rate_buckets','email_rate_events','email_delivery_outbox')
              AND has_any_column_privilege(c.oid,'REFERENCES'))
            OR (n.nspname='core_identity' AND c.relname='session_authentication'
              AND has_table_privilege(c.oid,'UPDATE,DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN'))
            OR (n.nspname='core_identity' AND c.relname='api_key_settings'
              AND has_table_privilege(c.oid,'DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN'))
            OR (n.nspname='core_identity' AND c.relname NOT IN ('oauth_flows','auth_attempts')
              AND has_table_privilege(c.oid,'DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN'))
            OR (n.nspname='core_billing' AND c.relname='account_policies'
              AND has_table_privilege(c.oid,'DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN'))
            OR (n.nspname='core_events' AND c.relname='capacity'
              AND (has_table_privilege(c.oid,'INSERT') OR has_any_column_privilege(c.oid,'INSERT')))))
        OR EXISTS(SELECT FROM pg_attribute a JOIN pg_class c ON c.oid=a.attrelid
          JOIN pg_namespace n ON n.oid=c.relnamespace
          WHERE a.attnum>0 AND NOT a.attisdropped AND (
            (n.nspname='core_identity' AND c.relname='session_authentication' AND a.attname<>'user_id')
            OR (n.nspname='core_identity' AND c.relname='email_addresses' AND a.attname NOT IN ('email_key','user_id','state','email_version','verified_at'))
            OR (n.nspname='core_identity' AND c.relname='email_challenges' AND a.attname NOT IN ('state','attempts','consumed_at','result_user_id'))
            OR (n.nspname='core_identity' AND c.relname='email_rate_buckets' AND a.attname<>'bucket')
            OR (n.nspname='core_identity' AND c.relname='email_rate_events')
            OR (n.nspname='core_identity' AND c.relname='email_delivery_outbox' AND a.attname NOT IN ('payload','status','error_class','lease_token','lease_until','smtp_started_at','finished_at'))
            OR (n.nspname='core_charging' AND c.relname='external_consumption' AND a.attname<>'refunded')
            OR (n.nspname='core_tool_market' AND c.relname='approvals' AND a.attname NOT IN ('revoked','used_calls','used_amount'))
            OR (n.nspname='core_tool_market' AND c.relname='calls' AND a.attname NOT IN ('receipt','result_hash'))
            OR (n.nspname='core_assistant_tools' AND (
              (c.relname='confirmations' AND a.attname NOT IN ('nonce_sha256','state','confirmed_at','execution_receipt','execution_sha256','executed_at'))
              OR (c.relname='key_creation_cards' AND a.attname NOT IN ('nonce_sha256','ciphertext','consumed_at'))
              OR c.relname NOT IN ('confirmations','key_creation_cards')))
            OR (n.nspname='core_assistant' AND c.relname='grants' AND a.attname<>'revoked')
            OR (n.nspname='core_assistant' AND c.relname='operations' AND a.attname NOT IN ('answer_text','completed_at','gift_receipt','gift_tool_id','gift_response_sha256'))
            OR (n.nspname='core_assistant' AND c.relname='agent_turns' AND a.attname NOT IN ('phase','revision','final_text','loaded_tools'))
            OR (n.nspname='core_assistant' AND c.relname='agent_rounds' AND a.attname NOT IN ('state','provider_response_json','provider_response_sha256'))
            OR (n.nspname='core_assistant' AND c.relname='agent_tool_operations' AND a.attname NOT IN ('state','claim_key','result_json','result_sha256','domain_receipt_id'))
            OR (n.nspname='core_assistant' AND c.relname='agent_tool_observations')
            OR (n.nspname='core_image' AND (c.relname<>'operations' OR a.attname NOT IN ('state','confirmed_at','confirmation_digest','confirmation_sid','charge_id','output','output_digest','image_usage','settled_credits')))
            OR (n.nspname='core_wallet' AND NOT (
              (c.relname='transfers' AND a.attname IN ('state','hold_journal','final_journal','recipient_user','confirmed_at','finished_at','confirmation_digest','confirmation_sid','confirmation_kind','confirmation_expires'))
              OR (c.relname='affiliate_claims' AND a.attname='outcome')))
            OR (n.nspname='core_bounties' AND NOT ((c.relname='projects' AND a.attname='body') OR (c.relname='confirmations' AND a.attname IN ('approved','csrf','browser_sid'))))
            OR (n.nspname='core_gift' AND c.relname='decisions' AND a.attname NOT IN ('claimed_at','ledger_journal_id'))
            OR (n.nspname='core_gift' AND c.relname='registration_profiles' AND a.attname<>'observed_at')
            OR (n.nspname='core_commerce' AND c.relname='orders' AND a.attname NOT IN ('state','settlement_journal_id','revision','delivery_reference'))
            OR (n.nspname='core_commerce' AND c.relname='key_scopes' AND a.attname<>'can_spend')
            OR (n.nspname='core_commerce' AND c.relname='refund_totals' AND a.attname NOT IN ('refunded_units','refunded_native','retired_quantity','quantity_basis','quantity_native','revision'))
            OR (n.nspname='core_events' AND c.relname='capacity' AND a.attname NOT IN ('pending_events','pending_bytes'))
            OR (n.nspname='core_abuse' AND c.relname='settings' AND a.attname NOT IN ('revision','document'))
            OR (n.nspname='core_abuse' AND c.relname='user_marks' AND a.attname NOT IN ('marked','policy_id','revision'))
            OR (n.nspname='core_abuse' AND c.relname='model_counters' AND a.attname<>'attempts')
            OR (n.nspname='core_abuse' AND c.relname='model_leases' AND a.attname<>'finished_at')
            OR (n.nspname='core_oauth' AND NOT (
              (c.relname='families' AND a.attname IN ('scopes','revoked_at'))
              OR (c.relname IN ('authorization_requests','authorization_codes','refresh_tokens') AND a.attname='consumed_at')))
            OR (n.nspname='core_market_oauth' AND NOT (
              (c.relname IN ('clients','families') AND a.attname='revoked_at')
              OR (c.relname IN ('requests','codes','tokens') AND a.attname='consumed_at'))))
          AND has_column_privilege(c.oid,a.attname,'UPDATE'))
        OR EXISTS(SELECT FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace
          WHERE n.nspname='core_commerce' AND p.proname='import_legacy_refund_grant'
            AND p.pronargs=1 AND p.proargtypes[0]='jsonb'::regtype
            AND has_function_privilege(p.oid,'EXECUTE'))
        OR has_function_privilege('core_billing.import_opening_balance(jsonb)','EXECUTE')
        OR has_function_privilege('core_billing.import_account_opening_counters(jsonb)','EXECUTE')
        OR has_function_privilege('core_billing.import_legacy_escrow_batch(jsonb)','EXECUTE')
        OR EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
          WHERE (n.nspname IN ('core_billing','core_history') AND CASE WHEN c.relkind='S'
            THEN has_sequence_privilege(c.oid,'USAGE,SELECT,UPDATE') ELSE FALSE END)
            OR (n.nspname IN ('core_assistant','core_gift','core_wallet') AND CASE WHEN c.relkind='S' THEN has_sequence_privilege(c.oid,'UPDATE') ELSE FALSE END))
    "#).fetch_one(&mut *connection).await?;
    if forbidden_write {
        return Err(RuntimeDatabaseError::UnsafePrivileges);
    }

    if required.ssmcp_relay && !crate::ssmcp_relay::has_runtime_access(connection).await? {
        return Err(RuntimeDatabaseError::MissingPrivileges);
    }
    crate::directory_ads::check_privileges(connection, required.directory_ads).await?;
    trust_policy::check(connection).await?;

    tool_market_credit::check(connection, required.tool_market).await?;
    operations::check(connection).await?;
    telegram::check(connection, required.web_identity).await?;
    federated_auth::check(connection, required.federated_auth).await?;
    checkins::check(connection, required.checkins).await?;
    checkin_challenges::check(connection, required.checkin_rewards).await?;
    product_features::check(connection, required.console).await?;
    legacy_affiliate_aliases::check(connection, required.web_identity).await?;
    weekly_discounts::check(connection, required).await?;
    legacy_discount_packet::check(connection, required.payments, required.console).await?;
    legacy_gifts::check(
        connection,
        required.assistant || required.assistant_agent || required.web_identity,
    )
    .await?;
    subscription_resets::check(
        connection,
        required.console
            || required.models
            || required.images
            || required.commerce
            || required.directory_ads
            || required.assistant
            || required.assistant_agent
            || required.tool_market,
    )
    .await?;
    account_security::check(connection, required.web_identity).await?;
    personal_tokens::check(connection, required.web_identity).await?;
    channel_accounting::check(connection, required.models).await?;
    channel_projection::check(connection, required.models).await?;
    channel_observations::check(connection, required.models).await?;
    route_runtime::check(connection, required.models).await?;
    assistant_agent::check(connection, required.assistant_agent).await?;
    managed_applications::check(connection, required.managed_applications).await?;

    // Identity is always mounted when the runtime has a database. Normal identity
    // operations must work; unsupported optional modules need no extra grants.
    let identity_complete: bool = sqlx::query_scalar(r#"
        SELECT has_schema_privilege('core_identity','USAGE')
          AND has_schema_privilege('core_charging','USAGE')
          AND NOT EXISTS(SELECT FROM (VALUES ('requests'),('usage_events'),('ledger_commands'),('refunds')) t(name)
            WHERE NOT has_table_privilege('core_charging.'||t.name,'SELECT'))
          AND has_schema_privilege('core_account_links','USAGE')
          AND has_table_privilege('core_account_links.oauth_states','SELECT')
          AND has_schema_privilege('core_abuse','USAGE')
          AND NOT EXISTS(SELECT FROM (VALUES ('settings'),('user_marks'),('previews'),('operations'),('audit'),('model_counters'),('model_leases'),('registration_observations')) t(name)
            WHERE NOT has_table_privilege('core_abuse.'||t.name,'SELECT'))
          AND NOT EXISTS(SELECT FROM (VALUES ('user_marks'),('previews'),('operations'),('audit'),('model_counters'),('model_leases'),('registration_observations')) t(name)
            WHERE NOT has_table_privilege('core_abuse.'||t.name,'INSERT'))
          AND has_column_privilege('core_abuse.settings','revision','UPDATE')
          AND has_column_privilege('core_abuse.settings','document','UPDATE')
          AND has_column_privilege('core_abuse.user_marks','marked','UPDATE')
          AND has_column_privilege('core_abuse.user_marks','policy_id','UPDATE')
          AND has_column_privilege('core_abuse.user_marks','revision','UPDATE')
          AND has_column_privilege('core_abuse.model_counters','attempts','UPDATE')
          AND has_column_privilege('core_abuse.model_leases','finished_at','UPDATE')
          AND has_table_privilege('core_abuse.model_counters','DELETE')
          AND has_table_privilege('core_abuse.model_leases','DELETE')
          AND has_sequence_privilege('core_abuse.audit_id_seq','USAGE')
          AND has_schema_privilege('core_meta','USAGE')
          AND has_schema_privilege('core_billing','USAGE')
          AND has_schema_privilege('core_history','USAGE')
          AND has_table_privilege('core_history.sources','SELECT')
          AND has_table_privilege('core_history.log_records','SELECT')
          AND has_table_privilege('core_history.scope_receipts','SELECT')
          AND has_table_privilege('core_history.finance_sources','SELECT')
          AND has_table_privilege('core_history.finance_users','SELECT')
          AND has_table_privilege('core_history.finance_topups','SELECT')
          AND has_table_privilege('core_history.finance_native_payments','SELECT')
          AND has_table_privilege('core_history.quota_aggregates','SELECT')
          AND has_table_privilege('core_history.legacy_passkey_handles','SELECT')
          AND has_schema_privilege('core_gift','USAGE')
          AND NOT EXISTS(SELECT FROM (VALUES ('risk_key'),('policy'),('qualifications')) t(name)
            WHERE NOT has_table_privilege('core_gift.'||t.name,'SELECT'))
          AND has_table_privilege('core_gift.qualifications','INSERT')
          AND has_function_privilege('core_gift.lock_eligibility(bigint)','EXECUTE')
          AND NOT EXISTS(SELECT FROM (VALUES ('accounts'),('users'),('teams'),('memberships'),('credentials'),('invites'),('password_logins'),('user_profiles'),('company_billing_profiles'),('web_sessions'),('api_key_settings'),('mfa_factors'),('mfa_enrollments'),('mfa_backup_codes'),('mfa_challenges')) t(name)
            CROSS JOIN (VALUES ('SELECT'),('INSERT'),('UPDATE')) p(privilege)
            WHERE NOT has_table_privilege('core_identity.'||t.name,p.privilege))
          AND NOT EXISTS(SELECT FROM (VALUES ('key_funding_rules'),('credential_grants'),('oauth_identities'),('audit'),('web_session_credentials'),('session_authentication')) t(name)
            CROSS JOIN (VALUES ('SELECT'),('INSERT')) p(privilege)
            WHERE NOT has_table_privilege('core_identity.'||t.name,p.privilege))
          AND NOT EXISTS(SELECT FROM (VALUES ('oauth_flows'),('auth_attempts')) t(name)
            CROSS JOIN (VALUES ('SELECT'),('INSERT'),('DELETE')) p(privilege)
            WHERE NOT has_table_privilege('core_identity.'||t.name,p.privilege))
          AND NOT EXISTS(SELECT FROM (VALUES ('email_addresses'),('email_challenges'),('email_rate_buckets'),('email_rate_events'),('email_delivery_outbox')) t(name)
            CROSS JOIN (VALUES ('SELECT'),('INSERT')) p(privilege)
            WHERE NOT has_table_privilege('core_identity.'||t.name,p.privilege))
          AND NOT EXISTS(SELECT FROM (VALUES
              ('email_addresses','email_key'),('email_addresses','user_id'),('email_addresses','state'),('email_addresses','email_version'),('email_addresses','verified_at'),
              ('email_challenges','state'),('email_challenges','attempts'),('email_challenges','consumed_at'),('email_challenges','result_user_id'),
              ('email_rate_buckets','bucket'),('email_delivery_outbox','payload'),('email_delivery_outbox','status'),('email_delivery_outbox','error_class'),
              ('email_delivery_outbox','lease_token'),('email_delivery_outbox','lease_until'),('email_delivery_outbox','smtp_started_at'),('email_delivery_outbox','finished_at'),
              ('session_authentication','user_id')) p(name,column_name)
            WHERE NOT has_column_privilege('core_identity.'||p.name,p.column_name,'UPDATE'))
          AND has_table_privilege('core_identity.auth_attempts','UPDATE')
          AND has_table_privilege('core_identity.user_routing_groups','SELECT')
          AND NOT EXISTS(SELECT FROM (VALUES ('user_id'),('group_name'),('enabled'),('source_reference')) p(name)
            WHERE NOT has_column_privilege('core_identity.user_routing_groups',p.name,'INSERT'))
          AND has_column_privilege('core_identity.user_routing_groups','enabled','UPDATE')
          AND has_table_privilege('core_identity.privileged_import_facts','SELECT')
          AND has_table_privilege('core_identity.permission_policies','SELECT')
          AND has_table_privilege('core_identity.permission_policy_rows','SELECT')
          AND NOT EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
            WHERE n.nspname='core_identity' AND CASE WHEN c.relkind='S' THEN NOT has_sequence_privilege(c.oid,'USAGE') ELSE FALSE END)
          AND NOT EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
            WHERE n.nspname='core_billing' AND c.relkind IN ('r','p')
              AND NOT has_table_privilege(c.oid,'SELECT'))
          AND (SELECT count(*)=7 AND coalesce(bool_and(has_table_privilege(c.oid,'SELECT')),false)
            FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
            WHERE n.nspname='core_meta' AND c.relkind IN ('r','p') AND c.relname IN
              ('schema_contract','component_contract','runtime_contract','schema_upgrades','component_upgrades','ledger_revisions','core59_to62_upgrades'))
          AND has_table_privilege('core_billing.balance_state','SELECT')
          AND has_table_privilege('core_billing.account_policies','SELECT')
          AND has_table_privilege('core_billing.account_policies','INSERT')
          AND has_table_privilege('core_billing.account_policies','UPDATE')
          AND has_function_privilege('core_billing.open_ledger_wallet(bigint)','EXECUTE')
          AND has_function_privilege('core_billing.post_ledger(jsonb)','EXECUTE')
          AND has_function_privilege('core_billing.legacy_escrow_finalize(jsonb,bigint,bigint)','EXECUTE')
    "#).fetch_one(&mut *connection).await?;
    if !identity_complete {
        return Err(RuntimeDatabaseError::MissingPrivileges);
    }

    if required.market_oauth {
        let complete:bool=sqlx::query_scalar(r#"
            SELECT has_schema_privilege('core_market_oauth','USAGE')
            AND NOT EXISTS(SELECT FROM (VALUES ('clients'),('requests'),('families'),('codes'),('tokens')) t(name)
              CROSS JOIN (VALUES ('SELECT'),('INSERT')) p(privilege)
              WHERE NOT has_table_privilege('core_market_oauth.'||t.name,p.privilege))
            AND has_column_privilege('core_market_oauth.clients','revoked_at','UPDATE')
            AND has_column_privilege('core_market_oauth.families','revoked_at','UPDATE')
            AND has_column_privilege('core_market_oauth.requests','consumed_at','UPDATE')
            AND has_column_privilege('core_market_oauth.codes','consumed_at','UPDATE')
            AND has_column_privilege('core_market_oauth.tokens','consumed_at','UPDATE')
            AND has_function_privilege('core_market_oauth.scope_set(text[])','EXECUTE')
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.oauth2 {
        let complete: bool = sqlx::query_scalar(r#"
          SELECT has_schema_privilege('core_oauth','USAGE')
          AND has_table_privilege('core_oauth.contract','SELECT')
          AND NOT EXISTS(SELECT FROM (VALUES ('families'),('authorization_requests'),('authorization_codes'),('access_tokens'),('refresh_tokens')) t(name)
            CROSS JOIN (VALUES ('SELECT'),('INSERT')) p(privilege)
            WHERE NOT has_table_privilege('core_oauth.'||t.name,p.privilege))
          AND has_column_privilege('core_oauth.families','scopes','UPDATE')
          AND has_column_privilege('core_oauth.families','revoked_at','UPDATE')
          AND NOT EXISTS(SELECT FROM (VALUES ('authorization_requests'),('authorization_codes'),('refresh_tokens')) t(name)
            WHERE NOT has_column_privilege('core_oauth.'||t.name,'consumed_at','UPDATE'))
          AND has_function_privilege('core_oauth.readonly_scope_set(text[])','EXECUTE')
          AND has_function_privilege('core_oauth.client_scope_set(text,text[],boolean)','EXECUTE')
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.web_identity {
        let complete: bool = sqlx::query_scalar(r#"
          SELECT has_table_privilege('core_identity.affiliate_codes','SELECT,INSERT')
            AND has_table_privilege('core_identity.affiliate_registrations','SELECT,INSERT')
            AND has_column_privilege('core_console.options','key','SELECT')
            AND has_column_privilege('core_console.options','value','SELECT')
            AND has_schema_privilege('core_wallet','USAGE')
            AND has_table_privilege('core_wallet.affiliate_claims','SELECT')
            AND has_column_privilege('core_wallet.affiliate_claims','outcome','UPDATE')
            AND NOT EXISTS(SELECT FROM (VALUES ('owner_user'),('account_id'),('session_id'),('amount'),('csrf_digest'),('expires_at')) c(name)
              WHERE NOT has_column_privilege('core_wallet.affiliate_claims',c.name,'INSERT'))
            AND has_sequence_privilege('core_wallet.affiliate_claims_id_seq','USAGE')
            AND has_sequence_privilege('core_wallet.affiliate_claims_id_seq','SELECT')
            AND has_schema_privilege('core_charging','USAGE')
            AND NOT EXISTS(SELECT FROM (VALUES ('budgets'),('requests'),('external_consumption'),('budget_opening_consumption')) t(name)
              WHERE NOT has_table_privilege('core_charging.'||t.name,'SELECT'))
            AND has_table_privilege('core_charging.budgets','INSERT')
            AND has_table_privilege('core_charging.budgets','UPDATE')
            AND has_table_privilege('core_charging.policy_events','INSERT')
            AND has_sequence_privilege('core_charging.budgets_id_seq','USAGE')
            AND has_sequence_privilege('core_charging.policy_events_id_seq','USAGE')
            AND has_function_privilege('core_charging.committed_credits(text,bigint,bigint,bigint)','EXECUTE')
            -- Self top-up history reads only the immutable import receipt columns.
            AND has_schema_privilege('core_migration','USAGE')
            AND has_column_privilege('core_migration.import_runs','migration_id','SELECT')
            AND has_column_privilege('core_migration.import_runs','manifest','SELECT')
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    // An enabled gateway supplies its own validated catalogue. Web identity
    // without that gateway reads only the published group/model projections.
    if required.web_identity && !required.models {
        let complete: bool = sqlx::query_scalar(r#"
          SELECT has_schema_privilege('public','USAGE')
            AND NOT EXISTS(SELECT FROM (VALUES ('routing_active_release'),('routing_groups'),('routing_routes')) t(name)
              WHERE NOT has_table_privilege('public.'||t.name,'SELECT'))
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.models
        || required.images
        || required.commerce
        || required.directory_ads
        || required.assistant
        || required.assistant_agent
    {
        let complete: bool = sqlx::query_scalar(r#"
          SELECT has_schema_privilege('core_charging','USAGE')
            AND NOT EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
              WHERE n.nspname='core_charging' AND c.relkind IN ('r','p') AND NOT has_table_privilege(c.oid,'SELECT'))
            AND NOT EXISTS(SELECT FROM (VALUES ('budgets'),('subscriptions'),('ledger_holds')) t(name)
              CROSS JOIN (VALUES ('INSERT'),('UPDATE')) p(privilege)
              WHERE NOT has_table_privilege('core_charging.'||t.name,p.privilege))
            AND NOT EXISTS(SELECT FROM (VALUES ('id'),('actor_user_id'),('key_id'),('oauth_source'),('assistant_grant_id'),('assistant_sponsor_account_id'),('owner_account_id'),('payer_account_id'),('fingerprint'),('worker_digest'),('spec_digest'),('price'),('source_subscription_id'),('source_start'),('source_end'),('authorized_at'),('lease_until'),('hard_deadline'),('state'),('reserved')) c(name)
              WHERE NOT has_column_privilege('core_charging.requests',c.name,'INSERT'))
            AND NOT EXISTS(SELECT FROM (VALUES ('state'),('reserved'),('input_tokens'),('cached_tokens'),('output_tokens'),('settled'),('refunded'),('lease_until'),('revision'),('outcome')) c(name)
              WHERE NOT has_column_privilege('core_charging.requests',c.name,'UPDATE'))
            AND NOT EXISTS(SELECT FROM (VALUES ('budget_checks'),('usage_events'),('refunds'),('policy_events'),('ledger_commands'),('external_consumption')) t(name)
              WHERE NOT has_table_privilege('core_charging.'||t.name,'INSERT'))
            AND has_column_privilege('core_charging.external_consumption','refunded','UPDATE')
            AND has_sequence_privilege('core_charging.budgets_id_seq','USAGE')
            AND has_sequence_privilege('core_charging.subscriptions_id_seq','USAGE')
            AND has_sequence_privilege('core_charging.policy_events_id_seq','USAGE')
            AND has_function_privilege('core_charging.period_window(text,bigint,bigint,bigint)','EXECUTE')
            AND has_function_privilege('core_charging.subscription_window(bigint,bigint)','EXECUTE')
            AND has_function_privilege('core_charging.committed_credits(text,bigint,bigint,bigint)','EXECUTE')
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.events || required.commerce {
        let complete: bool = sqlx::query_scalar(r#"
          SELECT has_schema_privilege('core_events','USAGE')
            AND has_table_privilege('core_events.capacity','SELECT')
            AND has_column_privilege('core_events.capacity','pending_events','UPDATE')
            AND has_column_privilege('core_events.capacity','pending_bytes','UPDATE')
            AND NOT EXISTS(SELECT FROM (VALUES ('subscriptions'),('outbox'),('deliveries'),('inbox')) t(name)
              CROSS JOIN (VALUES ('SELECT'),('INSERT'),('UPDATE')) p(privilege)
              WHERE NOT has_table_privilege('core_events.'||t.name,p.privilege))
            AND has_sequence_privilege('core_events.outbox_id_seq','USAGE')
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.console {
        let complete: bool = sqlx::query_scalar(
            r#"
          SELECT has_schema_privilege('core_console','USAGE')
            AND has_table_privilege('core_console.options','SELECT')
            AND has_table_privilege('core_console.initialization','SELECT')
            AND has_table_privilege('core_console.announcement_reads','SELECT')
            AND has_table_privilege('core_console.announcement_reads','INSERT')
            AND has_function_privilege('core_console.lock_public_options()','EXECUTE')
            AND has_function_privilege('core_console.write_public_option(text,text)','EXECUTE')
            AND has_function_privilege('core_console.write_display_exchange_rate(text)','EXECUTE')
            AND has_function_privilege('core_console.write_ip_access_rules(text)','EXECUTE')
            AND NOT EXISTS(SELECT FROM pg_proc p
              WHERE p.oid IN ('core_console.lock_public_options()'::regprocedure,
                              'core_console.write_public_option(text,text)'::regprocedure,
                              'core_console.write_display_exchange_rate(text)'::regprocedure,
                              'core_console.write_ip_access_rules(text)'::regprocedure)
                AND (NOT p.prosecdef OR p.proowner<>(SELECT relowner FROM pg_class
                  WHERE oid='core_console.options'::regclass)))
        "#,
        )
        .fetch_one(&mut *connection)
        .await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.models {
        let complete: bool = sqlx::query_scalar(r#"
          SELECT has_schema_privilege('core_model','USAGE')
            AND has_function_privilege('core_model.checkpoint_output(text,bytea,bigint,bytea,bigint,jsonb,boolean)','EXECUTE')
            AND has_function_privilege('core_model.completed_streams_after(integer,text)','EXECUTE')
            AND has_function_privilege('core_model.resolve_continuation(text,text)','EXECUTE')
            AND has_function_privilege('core_model.record_continuation(text,bytea,text,text,text,bytea,bigint)','EXECUTE')
            AND has_function_privilege('core_model.activate_continuation(text)','EXECUTE')
            AND has_function_privilege('core_model.activate_continuations_after(integer,text)','EXECUTE')
            AND has_function_privilege('public.routing_control_read()','EXECUTE')
            AND has_function_privilege('public.routing_control_publish(jsonb,jsonb,bigint,bigint)','EXECUTE')
            AND has_function_privilege('public.routing_control_publish(jsonb,jsonb,jsonb,bigint,bigint)','EXECUTE')
            AND has_function_privilege('public.routing_control_bindings(bigint)','EXECUTE')
            AND has_function_privilege('public.routing_control_secret_read(bigint,bigint)','EXECUTE')
            AND has_function_privilege('public.routing_control_secret_create(bigint,bigint,bigint,text,bytea)','EXECUTE')
            AND has_function_privilege('public.routing_control_secret_list(bigint)','EXECUTE')
            AND has_function_privilege('public.routing_control_secret_remove(bigint,bigint,bigint)','EXECUTE')
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.wallet {
        let complete:bool=sqlx::query_scalar(r#"
          SELECT has_schema_privilege('core_wallet','USAGE')
            AND has_table_privilege('core_wallet.transfers','SELECT')
            AND has_table_privilege('core_wallet.legacy_transfer_history','SELECT')
            AND NOT has_table_privilege('core_wallet.legacy_transfer_history','INSERT,UPDATE,DELETE,TRUNCATE')
            AND has_table_privilege('core_wallet.transfers','INSERT')
            AND has_sequence_privilege('core_wallet.transfers_id_seq','USAGE')
            AND has_sequence_privilege('core_wallet.transfers_id_seq','SELECT')
            AND NOT EXISTS(SELECT FROM (VALUES ('state'),('hold_journal'),('final_journal'),('recipient_user'),('confirmed_at'),('finished_at'),('confirmation_digest'),('confirmation_sid'),('confirmation_kind'),('confirmation_expires')) c(name)
              WHERE NOT has_column_privilege('core_wallet.transfers',c.name,'UPDATE'))
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.bounties {
        let complete:bool=sqlx::query_scalar(r#"
          SELECT has_schema_privilege('core_bounties','USAGE')
            AND has_schema_privilege('core_charging','USAGE')
            AND NOT EXISTS(SELECT FROM (VALUES ('budgets'),('requests'),('external_consumption'),('budget_opening_consumption')) t(name)
              WHERE NOT has_table_privilege('core_charging.'||t.name,'SELECT'))
            AND has_column_privilege('core_charging.budgets','revision','UPDATE')
            AND has_table_privilege('core_charging.external_consumption','INSERT')
            AND has_column_privilege('core_charging.external_consumption','refunded','UPDATE')
            AND has_function_privilege('core_charging.period_window(text,bigint,bigint,bigint)','EXECUTE')
            AND has_function_privilege('core_charging.committed_credits(text,bigint,bigint,bigint)','EXECUTE')
            AND NOT EXISTS(SELECT FROM (VALUES ('policy'),('projects'),('confirmations'),('operations')) t(name)
              WHERE NOT has_table_privilege('core_bounties.'||t.name,'SELECT'))
            AND NOT EXISTS(SELECT FROM (VALUES ('projects'),('operations')) t(name)
              WHERE NOT has_table_privilege('core_bounties.'||t.name,'INSERT'))
            AND NOT EXISTS(SELECT FROM (VALUES ('id'),('actor'),('credential'),('request'),('expires'),('policy')) c(name)
              WHERE NOT has_column_privilege('core_bounties.confirmations',c.name,'INSERT'))
            AND has_column_privilege('core_bounties.projects','body','UPDATE')
            AND NOT EXISTS(SELECT FROM (VALUES ('approved'),('csrf'),('browser_sid')) c(name)
              WHERE NOT has_column_privilege('core_bounties.confirmations',c.name,'UPDATE'))
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.images {
        // Resolve names inside optional schemas only after their USAGE grant.
        // Otherwise privilege probes themselves raise 42501 instead of reporting
        // the missing capability to installation/readiness callers.
        let visible: bool = sqlx::query_scalar("SELECT has_schema_privilege('core_image','USAGE') AND has_schema_privilege('core_tool_market','USAGE')")
            .fetch_one(&mut *connection).await?;
        if !visible {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
        let complete:bool=sqlx::query_scalar(r#"
          SELECT has_schema_privilege('core_image','USAGE')
            AND has_table_privilege('core_image.operations','SELECT') AND has_table_privilege('core_image.operations','INSERT')
            AND NOT EXISTS(SELECT FROM (VALUES ('state'),('confirmed_at'),('confirmation_digest'),('confirmation_sid'),('charge_id'),('output'),('output_digest'),('image_usage'),('settled_credits')) c(name)
              WHERE NOT has_column_privilege('core_image.operations',c.name,'UPDATE'))
            AND has_column_privilege('core_charging.requests','image_operation_id','INSERT')
            AND has_column_privilege('core_charging.requests','image_usage','UPDATE')
            AND has_function_privilege('core_image.valid_output(jsonb)','EXECUTE')
            AND has_function_privilege('core_image.native_counter(jsonb,numeric)','EXECUTE')
            AND has_function_privilege('core_image.native_reservation(jsonb,jsonb)','EXECUTE')
            AND has_function_privilege('core_image.valid_native_tokens(jsonb)','EXECUTE')
            AND has_function_privilege('core_image.valid_native_usage(jsonb)','EXECUTE')
            AND has_function_privilege('core_image.valid_image_usage(jsonb)','EXECUTE')
            AND has_function_privilege('core_tool_market.lock_builtin_context(text)','EXECUTE')
            AND has_schema_privilege('core_tool_market','USAGE')
            AND NOT EXISTS(SELECT FROM (VALUES ('credit_calls'),('credit_consents'),('credit_quotes'),('credit_builtin_bindings')) t(name)
              WHERE NOT has_table_privilege('core_tool_market.'||t.name,'SELECT'))
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.commerce {
        let complete: bool = sqlx::query_scalar(
            r#"
          SELECT has_schema_privilege('core_commerce','USAGE')
            AND has_table_privilege('core_commerce.orders','SELECT')
            AND has_table_privilege('core_commerce.orders','INSERT')
            AND has_column_privilege('core_commerce.orders','state','UPDATE')
            AND has_column_privilege('core_commerce.orders','settlement_journal_id','UPDATE')
            AND has_column_privilege('core_commerce.orders','revision','UPDATE')
            AND has_column_privilege('core_commerce.orders','delivery_reference','UPDATE')
            AND has_table_privilege('core_commerce.operations','SELECT')
            AND has_table_privilege('core_commerce.operations','INSERT')
            AND has_table_privilege('core_commerce.key_scopes','SELECT')
            AND has_table_privilege('core_commerce.key_scopes','INSERT')
            AND has_column_privilege('core_commerce.key_scopes','can_spend','UPDATE')
            AND has_table_privilege('core_commerce.refund_operations','SELECT')
            AND has_table_privilege('core_commerce.refund_operations','INSERT')
            AND has_table_privilege('core_commerce.refund_totals','SELECT')
            AND has_column_privilege('core_commerce.refund_totals','order_id','INSERT')
            AND NOT EXISTS(SELECT FROM (VALUES ('refunded_units'),('refunded_native'),('retired_quantity'),('quantity_basis'),('quantity_native'),('revision')) AS permitted(column_name)
              WHERE NOT has_column_privilege('core_commerce.refund_totals',permitted.column_name,'UPDATE'))
            AND has_function_privilege('core_commerce.post_refund_delta(bigint,text,jsonb,bigint,bigint,boolean)','EXECUTE')
            AND has_sequence_privilege('core_commerce.orders_id_seq','USAGE')
            AND has_table_privilege('core_commerce.legacy_refund_grants','SELECT')
            AND has_table_privilege('core_commerce.legacy_refund_operations','SELECT')
            AND has_function_privilege('core_commerce.finalize_legacy_refund(jsonb,bytea,bigint,bigint)','EXECUTE')
        "#,
        )
        .fetch_one(&mut *connection)
        .await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.payments {
        // Frozen legacy bases/holds are owner-only inputs. Payment runtime
        // reads them, while the independent negative guards reject write ACLs.
        let complete: bool = sqlx::query_scalar(
            r#"
          SELECT has_schema_privilege('core_payments','USAGE')
            AND NOT EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
              CROSS JOIN (VALUES ('SELECT'),('INSERT')) AS p(privilege)
              WHERE n.nspname='core_payments' AND c.relkind IN ('r','p')
                AND NOT (c.relname IN ('legacy_bases','legacy_discount_bases','legacy_discount_holds')
                  AND p.privilege='INSERT')
                AND NOT has_table_privilege(c.oid,p.privilege))
            AND has_table_privilege('core_payments.legacy_discount_consumptions','SELECT')
            AND has_table_privilege('core_payments.intents','UPDATE')
            AND has_table_privilege('core_payments.refund_holds','UPDATE')
            AND has_table_privilege('core_payments.discount_codes','UPDATE')
            AND has_table_privilege('core_payments.discount_reservations','UPDATE')
            AND has_sequence_privilege('core_payments.discount_codes_id_seq','USAGE')
            AND has_sequence_privilege('core_payments.discount_codes_id_seq','SELECT')
            AND has_sequence_privilege('core_payments.intents_id_seq','USAGE')
            AND has_sequence_privilege('core_payments.intents_id_seq','SELECT')
        "#,
        )
        .fetch_one(&mut *connection)
        .await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.assistant_tools {
        let complete:bool=sqlx::query_scalar(r#"
          SELECT has_schema_privilege('core_assistant_tools','USAGE')
            AND has_schema_privilege('core_humangrant','USAGE')
            AND has_table_privilege('core_humangrant.human_grant_gate','SELECT')
            AND has_column_privilege('core_humangrant.human_grant_gate','revision','UPDATE')
            AND has_table_privilege('core_assistant_tools.confirmations','SELECT')
            AND has_table_privilege('core_assistant_tools.confirmations','INSERT')
            AND has_column_privilege('core_assistant_tools.confirmations','nonce_sha256','UPDATE')
            AND has_column_privilege('core_assistant_tools.confirmations','state','UPDATE')
            AND has_column_privilege('core_assistant_tools.confirmations','confirmed_at','UPDATE')
            AND has_column_privilege('core_assistant_tools.confirmations','execution_receipt','UPDATE')
            AND has_column_privilege('core_assistant_tools.confirmations','execution_sha256','UPDATE')
            AND has_column_privilege('core_assistant_tools.confirmations','executed_at','UPDATE')
            AND has_table_privilege('core_assistant_tools.key_creation_cards','SELECT')
            AND has_table_privilege('core_assistant_tools.key_creation_cards','INSERT')
            AND has_column_privilege('core_assistant_tools.key_creation_cards','nonce_sha256','UPDATE')
            AND has_column_privilege('core_assistant_tools.key_creation_cards','ciphertext','UPDATE')
            AND has_column_privilege('core_assistant_tools.key_creation_cards','consumed_at','UPDATE')
            AND EXISTS(SELECT FROM pg_catalog.pg_proc function
              JOIN pg_catalog.pg_namespace namespace ON namespace.oid=function.pronamespace
              WHERE namespace.nspname='core_assistant_tools'
                AND function.proname='market_confirmation_bound' AND function.prokind='f'
                AND function.pronargs=1 AND function.proargtypes[0]='pg_catalog.text'::regtype
                AND function.prorettype='pg_catalog.bool'::regtype AND NOT function.proretset
                AND has_function_privilege(function.oid,'EXECUTE'))
            AND (SELECT count(*) FROM pg_catalog.pg_trigger trigger JOIN pg_catalog.pg_class relation ON relation.oid=trigger.tgrelid JOIN pg_catalog.pg_namespace namespace ON namespace.oid=relation.relnamespace WHERE namespace.nspname='core_assistant_tools' AND relation.relname='key_creation_cards'
              AND tgname IN ('assistant_key_card_immutable','assistant_key_card_no_truncate','assistant_key_card_execution_binding')
              AND NOT tgisinternal AND tgenabled='O')=3
            AND EXISTS(SELECT FROM pg_catalog.pg_trigger trigger
              JOIN pg_catalog.pg_class relation ON relation.oid=trigger.tgrelid
              JOIN pg_catalog.pg_namespace namespace ON namespace.oid=relation.relnamespace
              WHERE namespace.nspname='core_assistant_tools' AND relation.relname='confirmations'
                AND trigger.tgname='assistant_confirmation_execution_binding' AND NOT trigger.tgisinternal
                AND trigger.tgenabled='O' AND trigger.tgdeferrable AND trigger.tginitdeferred)
            AND has_schema_privilege('core_payments','USAGE')
            AND NOT EXISTS(SELECT FROM (VALUES ('intents'),('accepted_proofs'),('refund_holds'),('blocked_refunds')) t(name)
              WHERE NOT has_table_privilege('core_payments.'||t.name,'SELECT'))
            -- Startup reads the durable agent journal before enabling tools;
            -- mirror its exact columns so check-db cannot pass a failing start.
            AND has_schema_privilege('core_assistant','USAGE')
            AND NOT EXISTS(SELECT FROM (VALUES
                ('agent_tool_operations','id'),('agent_tool_operations','arguments_json'),
                ('agent_tool_operations','resource_schema_sha256'),('agent_tool_operations','resource_price_sha256'),
                ('agent_tool_operations','turn_id'),('agent_tool_operations','round_id'),
                ('agent_turns','id'),('agent_turns','session_id'),('agent_turns','host_policy'),
                ('agent_turns','source_web_session_sid'),('agent_rounds','id'),('agent_rounds','model_request_id')) t(name,col)
              WHERE NOT has_column_privilege('core_assistant.'||t.name,t.col,'SELECT'))
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.assistant || required.assistant_agent {
        let complete: bool = sqlx::query_scalar(
            r#"
          SELECT has_schema_privilege('core_assistant','USAGE')
            AND NOT EXISTS(SELECT FROM (VALUES ('conversations'),('grants'),('operations')) t(name)
              CROSS JOIN (VALUES ('SELECT'),('INSERT')) p(privilege)
              WHERE NOT has_table_privilege('core_assistant.'||t.name,p.privilege))
            AND has_column_privilege('core_assistant.grants','revoked','UPDATE')
            AND has_column_privilege('core_assistant.operations','answer_text','UPDATE')
            AND has_column_privilege('core_assistant.operations','completed_at','UPDATE')
            AND has_column_privilege('core_assistant.operations','gift_receipt','UPDATE')
            AND has_column_privilege('core_assistant.operations','gift_tool_id','UPDATE')
            AND has_column_privilege('core_assistant.operations','gift_response_sha256','UPDATE')
            AND has_sequence_privilege('core_assistant.operations_position_seq','USAGE')
            AND has_sequence_privilege('core_assistant.operations_position_seq','SELECT')
            AND NOT EXISTS(SELECT FROM (VALUES ('decisions'),('registration_profiles'),('fingerprints')) t(name)
              CROSS JOIN (VALUES ('SELECT'),('INSERT')) p(privilege)
              WHERE NOT has_table_privilege('core_gift.'||t.name,p.privilege))
            AND has_column_privilege('core_gift.decisions','claimed_at','UPDATE')
            AND has_column_privilege('core_gift.decisions','ledger_journal_id','UPDATE')
            AND has_column_privilege('core_gift.registration_profiles','observed_at','UPDATE')
            AND has_table_privilege('core_gift.fingerprints','DELETE')
            AND has_sequence_privilege('core_gift.fingerprints_id_seq','USAGE')
            AND has_sequence_privilege('core_gift.fingerprints_id_seq','SELECT')
        "#,
        )
        .fetch_one(&mut *connection)
        .await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    if required.tool_market {
        let complete:bool=sqlx::query_scalar(r#"
          SELECT has_schema_privilege('core_tool_market','USAGE')
            AND has_table_privilege('core_tool_market.publishers','SELECT')
            AND NOT EXISTS(SELECT FROM (VALUES ('quotes'),('approvals'),('calls')) t(name)
              CROSS JOIN (VALUES ('SELECT'),('INSERT')) p(privilege)
              WHERE NOT has_table_privilege('core_tool_market.'||t.name,p.privilege))
            AND has_column_privilege('core_tool_market.approvals','revoked','UPDATE')
            AND has_column_privilege('core_tool_market.approvals','used_calls','UPDATE')
            AND has_column_privilege('core_tool_market.approvals','used_amount','UPDATE')
            AND has_column_privilege('core_tool_market.calls','receipt','UPDATE')
            AND has_column_privilege('core_tool_market.calls','result_hash','UPDATE')
            AND has_schema_privilege('core_charging','USAGE')
            AND NOT EXISTS(SELECT FROM (VALUES ('budgets'),('subscriptions'),('requests'),('external_consumption'),('budget_opening_consumption'),('subscription_opening_consumption')) t(name)
              WHERE NOT has_table_privilege('core_charging.'||t.name,'SELECT'))
            AND has_table_privilege('core_charging.external_consumption','INSERT')
            AND has_column_privilege('core_charging.external_consumption','refunded','UPDATE')
            AND has_table_privilege('core_charging.budget_checks','INSERT')
            AND has_function_privilege('core_charging.period_window(text,bigint,bigint,bigint)','EXECUTE')
            AND has_function_privilege('core_charging.subscription_window(bigint,bigint)','EXECUTE')
            AND has_function_privilege('core_charging.committed_credits(text,bigint,bigint,bigint)','EXECUTE')
        "#).fetch_one(&mut *connection).await?;
        if !complete {
            return Err(RuntimeDatabaseError::MissingPrivileges);
        }
    }
    Ok(())
}
