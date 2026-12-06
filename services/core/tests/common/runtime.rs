use sqlx::{PgPool, postgres::PgPoolOptions};

/// Synthetic role scoped to this test's SQLx-owned database. Never used by a
/// developer/production database, and removed explicitly after closing children.
pub struct RuntimeRole {
    pub pool: PgPool,
    /// Some importers connect through `pool` and never read the URL.
    #[allow(dead_code)]
    pub url: String,
    pub name: String,
    owner: PgPool,
}
impl RuntimeRole {
    pub async fn create(owner: &PgPool) -> Self {
        let name = format!(
            "lmm_runtime_test_{}_{:016x}",
            std::process::id(),
            rand::random::<u64>()
        );
        let password = format!(
            "{:032x}{:032x}",
            rand::random::<u128>(),
            rand::random::<u128>()
        );
        let database = owner.connect_options().get_database().unwrap().to_owned();
        assert!(
            database
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(r#"
            CREATE ROLE {name} LOGIN PASSWORD '{password}' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;
            REVOKE CREATE,TEMPORARY ON DATABASE "{database}" FROM PUBLIC;
            REVOKE CREATE ON SCHEMA public FROM PUBLIC;
            GRANT CONNECT ON DATABASE "{database}" TO {name};
            GRANT USAGE ON SCHEMA core_meta,core_identity,core_billing TO {name};
            GRANT SELECT ON core_meta.schema_contract TO {name};
            GRANT SELECT ON ALL TABLES IN SCHEMA core_billing TO {name};
            GRANT SELECT,INSERT,UPDATE ON core_identity.accounts,core_identity.users,core_identity.teams,core_identity.memberships,core_identity.credentials,core_identity.invites,core_identity.password_logins,core_identity.user_profiles,core_identity.company_billing_profiles,core_identity.web_sessions,core_identity.api_key_settings,core_identity.mfa_factors,core_identity.mfa_enrollments,core_identity.mfa_backup_codes,core_identity.mfa_challenges TO {name};
            GRANT SELECT,INSERT ON core_identity.key_funding_rules,core_identity.credential_grants,core_identity.oauth_identities,core_identity.audit,core_identity.web_session_credentials,core_identity.session_authentication TO {name};
            GRANT SELECT,INSERT,DELETE ON core_identity.oauth_flows TO {name};
            GRANT SELECT,INSERT,UPDATE,DELETE ON core_identity.auth_attempts TO {name};
            GRANT SELECT ON core_identity.developer_access,core_identity.user_routing_groups,core_identity.privileged_import_facts,core_identity.permission_policies,core_identity.permission_policy_rows TO {name};
            GRANT USAGE ON ALL SEQUENCES IN SCHEMA core_identity TO {name};
            GRANT SELECT,INSERT,UPDATE ON core_billing.account_policies TO {name};
            GRANT EXECUTE ON FUNCTION core_billing.open_ledger_wallet(bigint),core_billing.post_ledger(jsonb),core_billing.legacy_escrow_finalize(jsonb,bigint,bigint) TO {name};
        "#))).execute(owner).await.unwrap();
        // Exercise the deployed column grants, never a test-only privilege bypass.
        let access_grants = include_str!("../../../../deployment/postgres/grant-core-runtime.sql")
            .split_once("-- BEGIN native-user-access runtime grants\n")
            .unwrap()
            .1
            .split_once("-- END native-user-access runtime grants")
            .unwrap()
            .0
            .replace(":\"runtime_role\"", &name);
        sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&access_grants))
            .execute(owner)
            .await
            .unwrap();
        // Identity/ledger-only fixtures have no Core installer metadata. Grant
        // only the explicitly named tables their installer actually created.
        for table in [
            "component_contract",
            "runtime_contract",
            "schema_upgrades",
            "component_upgrades",
            "ledger_revisions",
        ] {
            let relation = format!("core_meta.{table}");
            let installed: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
                .bind(&relation)
                .fetch_one(owner)
                .await
                .unwrap();
            if installed {
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                    "GRANT SELECT ON {relation} TO {name}"
                )))
                .execute(owner)
                .await
                .unwrap();
            }
        }
        // Historical upgrade fixtures create the role before the Core62 suffix.
        let core62_installed: bool =
            sqlx::query_scalar("SELECT to_regclass('core_meta.core59_to62_upgrades') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if core62_installed {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "GRANT SELECT ON core_meta.core59_to62_upgrades TO {name}"
            )))
            .execute(owner)
            .await
            .unwrap();
        }
        let accounting_installed: bool =
            sqlx::query_scalar("SELECT to_regnamespace('core_channels') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if accounting_installed {
            let grants = include_str!("../../../../deployment/postgres/grant-core-runtime.sql")
                .split_once("-- BEGIN channel-accounting runtime grants\n")
                .unwrap()
                .1
                .split_once("-- END channel-accounting runtime grants")
                .unwrap()
                .0
                .replace(":\"runtime_role\"", &name);
            sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&grants))
                .execute(owner)
                .await
                .unwrap();
        }
        let projection_installed: bool =
            sqlx::query_scalar("SELECT to_regclass('core_channels.projection_state') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if projection_installed {
            let grants = include_str!("../../../../deployment/postgres/grant-core-runtime.sql")
                .split_once("-- BEGIN channel-projection runtime grants\n")
                .unwrap()
                .1
                .split_once("-- END channel-projection runtime grants")
                .unwrap()
                .0
                .replace(":\"runtime_role\"", &name);
            sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&grants))
                .execute(owner)
                .await
                .unwrap();
        }
        let route_runtime: bool =
            sqlx::query_scalar("SELECT to_regclass('core_channels.affinity_cache') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if route_runtime {
            let grants = include_str!("../../schema/route_runtime_grants.sql")
                .replace(":\"runtime_role\"", &name);
            sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&grants))
                .execute(owner)
                .await
                .unwrap();
        }
        let affinity_capacity: bool = sqlx::query_scalar(
            "SELECT to_regprocedure('public.routing_affinity_capacity()') IS NOT NULL",
        )
        .fetch_one(owner)
        .await
        .unwrap();
        if affinity_capacity {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "GRANT EXECUTE ON FUNCTION public.routing_affinity_capacity(),public.routing_affinity_lock() TO {name}"
            )))
            .execute(owner)
            .await
            .unwrap();
        }
        let observations_installed: bool = sqlx::query_scalar(
            "SELECT to_regclass('core_channels.catalog_observations') IS NOT NULL",
        )
        .fetch_one(owner)
        .await
        .unwrap();
        if observations_installed {
            let grants = include_str!("../../../../deployment/postgres/grant-core-runtime.sql")
                .split_once("-- BEGIN channel-observations runtime grants\n")
                .unwrap()
                .1
                .split_once("-- END channel-observations runtime grants")
                .unwrap()
                .0
                .replace(":\"runtime_role\"", &name);
            sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&grants))
                .execute(owner)
                .await
                .unwrap();
        }
        let links_installed: bool =
            sqlx::query_scalar("SELECT to_regnamespace('core_account_links') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if links_installed {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!("GRANT USAGE ON SCHEMA core_account_links TO {name}; GRANT SELECT ON core_account_links.oauth_states TO {name}")))
                .execute(owner).await.unwrap();
        }
        let email_installed: bool =
            sqlx::query_scalar("SELECT to_regclass('core_identity.email_addresses') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if email_installed {
            let grants = include_str!("../../../../deployment/postgres/grant-core-runtime.sql")
                .split_once(
                    "-- Email authority and delivery: only the columns changed by the writers.\n",
                )
                .unwrap()
                .1
                .split_once("\\if :enable_oauth2\n")
                .unwrap()
                .0
                .replace(":\"runtime_role\"", &name);
            sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&grants))
                .execute(owner)
                .await
                .unwrap();
        }
        // Identity/ledger-only fixtures intentionally omit optional components.
        // Complete runtime provisioning/checking remains strict in production.
        let operations_installed: bool =
            sqlx::query_scalar("SELECT to_regnamespace('core_operations') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if operations_installed {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!("GRANT USAGE ON SCHEMA core_operations TO {name}; GRANT SELECT,INSERT ON core_operations.log_cleanup_jobs TO {name}; GRANT USAGE ON SEQUENCE core_operations.log_cleanup_jobs_id_seq TO {name}; GRANT SELECT,INSERT,UPDATE,DELETE ON core_operations.instances TO {name}; GRANT EXECUTE ON FUNCTION core_operations.run_log_cleanup_batch() TO {name}")))
                .execute(owner).await.unwrap();
        }
        let limits_installed: bool =
            sqlx::query_scalar("SELECT to_regnamespace('core_request_limits') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if limits_installed {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!("GRANT USAGE ON SCHEMA core_request_limits TO {name}; GRANT SELECT ON core_request_limits.policy,core_request_limits.auto_policy TO {name}; GRANT EXECUTE ON FUNCTION core_request_limits.admit(bigint,text,text),core_request_limits.write_policy(bigint,boolean,integer,integer,jsonb,bigint),core_request_limits.write_auto_groups(bigint,text[],bigint) TO {name}")))
                .execute(owner).await.unwrap();
        }
        let abuse_installed: bool =
            sqlx::query_scalar("SELECT to_regnamespace('core_abuse') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if abuse_installed {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                r#"
-- Abuse administration is checked against canonical superadmin Sessions in Rust.
-- Secrets are host-private references; audit/operations/previews are append-only.
GRANT USAGE ON SCHEMA core_abuse TO {name};
GRANT SELECT ON ALL TABLES IN SCHEMA core_abuse TO {name};
GRANT UPDATE (revision,document) ON core_abuse.settings TO {name};
GRANT INSERT,UPDATE (marked,policy_id,revision) ON core_abuse.user_marks TO {name};
GRANT INSERT ON core_abuse.previews,core_abuse.operations,core_abuse.audit,core_abuse.registration_observations TO {name};
GRANT INSERT,UPDATE (attempts),DELETE ON core_abuse.model_counters TO {name};
GRANT INSERT,UPDATE (finished_at),DELETE ON core_abuse.model_leases TO {name};
GRANT USAGE ON SEQUENCE core_abuse.audit_id_seq TO {name};
            "#
            )))
            .execute(owner)
            .await
            .unwrap();
        }
        let history_installed: bool =
            sqlx::query_scalar("SELECT to_regnamespace('core_history') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if history_installed {
            let compatibility_installed: bool = sqlx::query_scalar(
                "SELECT to_regclass('core_history.quota_aggregates') IS NOT NULL AND to_regclass('core_history.legacy_passkey_handles') IS NOT NULL",
            ).fetch_one(owner).await.unwrap();
            if compatibility_installed {
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                    "GRANT SELECT ON core_history.quota_aggregates,core_history.legacy_passkey_handles TO {name}"
                ))).execute(owner).await.unwrap();
            }
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "GRANT USAGE ON SCHEMA core_history TO {0}; GRANT SELECT ON core_history.sources,core_history.log_records,core_history.scope_receipts TO {0}",
                name
            )))
            .execute(owner)
            .await
            .unwrap();
            let finance_installed: bool = sqlx::query_scalar(
                "SELECT count(*)=4 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='core_history' AND c.relkind IN ('r','v') AND c.relname IN ('finance_sources','finance_users','finance_topups','finance_native_payments')",
            ).fetch_one(owner).await.unwrap();
            if finance_installed {
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                    "GRANT SELECT ON core_history.finance_sources,core_history.finance_users,core_history.finance_topups,core_history.finance_native_payments TO {name}"
                ))).execute(owner).await.unwrap();
            }
        }
        let gift_installed: bool =
            sqlx::query_scalar("SELECT to_regnamespace('core_gift') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if gift_installed {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!("GRANT USAGE ON SCHEMA core_gift TO {0}; GRANT SELECT ON core_gift.risk_key,core_gift.policy,core_gift.qualifications TO {0}; GRANT INSERT ON core_gift.qualifications TO {0}; GRANT EXECUTE ON FUNCTION core_gift.lock_eligibility(bigint) TO {0}",name)))
                .execute(owner).await.unwrap();
        }
        let legacy_gift_installed: bool =
            sqlx::query_scalar("SELECT to_regclass('core_gift.legacy_installations') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if legacy_gift_installed {
            let sql = include_str!("../../schema/gift_legacy_continuation_grants.sql")
                .replace(":\"runtime_role\"", &name);
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(owner)
                .await
                .unwrap();
        }
        let telegram_installed: bool = sqlx::query_scalar(
            "SELECT count(*)=3 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='core_telegram_auth' AND c.relkind='r' AND c.relname IN ('bindings','flows','assertions')",
        ).fetch_one(owner).await.unwrap();
        if telegram_installed {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "GRANT USAGE ON SCHEMA core_telegram_auth TO {name}; GRANT SELECT ON core_telegram_auth.bindings,core_telegram_auth.flows,core_telegram_auth.assertions TO {name}; GRANT INSERT(subject,user_id),UPDATE(revoked_at) ON core_telegram_auth.bindings TO {name}; GRANT INSERT(token_digest,purpose,binding_digest,user_id,user_version,sid),UPDATE(consumed_at),DELETE ON core_telegram_auth.flows TO {name}; GRANT INSERT(digest),DELETE ON core_telegram_auth.assertions TO {name}",
            ))).execute(owner).await.unwrap();
        }
        // Identity history reads use charging evidence independently of retired pricing tables.
        let charging_installed: bool = sqlx::query_scalar(
            "SELECT count(*)=4 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='core_charging' AND c.relkind='r' AND c.relname IN ('requests','usage_events','ledger_commands','refunds')",
        )
        .fetch_one(owner)
        .await
        .unwrap();
        if charging_installed {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "GRANT USAGE ON SCHEMA core_charging TO {name}; GRANT SELECT ON core_charging.requests,core_charging.usage_events,core_charging.ledger_commands,core_charging.refunds TO {name}",
            )))
            .execute(owner)
            .await
            .unwrap();
        }
        let mut url = reqwest::Url::parse(&std::env::var("DATABASE_URL").unwrap()).unwrap();
        assert!(matches!(url.host_str(), Some("localhost" | "127.0.0.1")));
        url.set_path(&database);
        url.set_username(&name).unwrap();
        url.set_password(Some(&password)).unwrap();
        let url = url.to_string();
        let personal_tokens_installed: bool =
            sqlx::query_scalar("SELECT to_regnamespace('core_personal_tokens') IS NOT NULL")
                .fetch_one(owner)
                .await
                .unwrap();
        if personal_tokens_installed {
            let grants = include_str!("../../src/identity/personal_token/grants.sql")
                .replace(":\"runtime_role\"", &name);
            sqlx::raw_sql(sqlx::AssertSqlSafe(grants))
                .execute(owner)
                .await
                .unwrap();
        }
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .connect(&url)
            .await
            .unwrap();
        Self {
            pool,
            url,
            name,
            owner: owner.clone(),
        }
    }
    #[allow(dead_code)] // Importers with only the base grants do not call this.
    pub async fn optional(&self, schema: &str) {
        if matches!(schema, "core_charging" | "core_tool_market") {
            let installed: bool = sqlx::query_scalar(
                "SELECT to_regclass('core_charging.subscription_request_resets') IS NOT NULL",
            )
            .fetch_one(&self.owner)
            .await
            .unwrap();
            if installed {
                let sql = include_str!("../../../../deployment/postgres/grant-core-runtime.sql")
                    .split_once("-- BEGIN subscription-reset charging runtime grants\n")
                    .unwrap()
                    .1
                    .split_once("-- END subscription-reset charging runtime grants")
                    .unwrap()
                    .0
                    .replace(":\"runtime_role\"", &self.name);
                sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                    .execute(&self.owner)
                    .await
                    .unwrap();
            }
        }
        let fragments: &[&str] = match schema {
            "core_subscriptions" => &["subscriptions"],
            "core_promotions" => &["promotions"],
            "core_console" => &["notifications", "subscriptions", "promotions"],
            // account-security includes the narrow account-appeals grants.
            "web_identity" => &[
                "account-security",
                "wallet-topup-history",
                "affiliate-claims",
            ],
            _ => &[],
        };
        for fragment in fragments {
            let namespace = match *fragment {
                "account-security" => "core_passkeys".to_owned(),
                "wallet-topup-history" => "core_migration".to_owned(),
                "affiliate-claims" => "core_wallet".to_owned(),
                other => format!("core_{other}"),
            };
            let installed: bool = if *fragment == "affiliate-claims" {
                sqlx::query_scalar("SELECT to_regclass('core_wallet.affiliate_claims') IS NOT NULL")
                    .fetch_one(&self.owner)
                    .await
                    .unwrap()
            } else {
                sqlx::query_scalar("SELECT to_regnamespace($1) IS NOT NULL")
                    .bind(namespace)
                    .fetch_one(&self.owner)
                    .await
                    .unwrap()
            };
            if installed {
                let script = include_str!("../../../../deployment/postgres/grant-core-runtime.sql");
                let begin = format!("-- BEGIN {fragment} runtime grants\n");
                let end = format!("-- END {fragment} runtime grants");
                let mut sql = script
                    .split_once(&begin)
                    .unwrap()
                    .1
                    .split_once(&end)
                    .unwrap()
                    .0
                    .replace(":\"runtime_role\"", &self.name);
                // Some tests deliberately install the older, partial
                // promotions component. Current full installs require all
                // continuation grants; only those historical fixtures omit it.
                if *fragment == "promotions" {
                    let continuation: bool = sqlx::query_scalar(
                        "SELECT to_regclass('core_promotions.legacy_red_packet_bases') IS NOT NULL",
                    )
                    .fetch_one(&self.owner)
                    .await
                    .unwrap();
                    if !continuation {
                        let (before, rest) = sql
                            .split_once("-- BEGIN legacy-packet-continuity runtime grants\n")
                            .unwrap();
                        let (_, after) = rest
                            .split_once("-- END legacy-packet-continuity runtime grants\n")
                            .unwrap();
                        sql = format!("{before}{after}");
                    }
                }
                sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&sql))
                    .execute(&self.owner)
                    .await
                    .unwrap();
            }
        }
        if matches!(schema, "core_subscriptions" | "core_promotions") {
            return;
        }
        if schema == "core_checkin_challenges" {
            let grants = include_str!("../../schema/checkin_challenges_grants.sql")
                .replace(":\"runtime_role\"", &self.name);
            sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&grants))
                .execute(&self.owner)
                .await
                .unwrap();
            return;
        }
        if schema == "core_checkins" {
            let script = include_str!("../../../../deployment/postgres/grant-core-runtime.sql");
            let grants = script
                .split_once("-- BEGIN checkins runtime grants\n")
                .unwrap()
                .1
                .split_once("-- END checkins runtime grants")
                .unwrap()
                .0
                .replace(":\"runtime_role\"", &self.name);
            sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&grants))
                .execute(&self.owner)
                .await
                .unwrap();
            return;
        }
        if schema == "core_assistant_agent" {
            let script = include_str!("../../../../deployment/postgres/grant-core-runtime.sql");
            let sql = script
                .split_once("-- BEGIN assistant-agent runtime grants\n")
                .unwrap()
                .1
                .split_once("-- END assistant-agent runtime grants")
                .unwrap()
                .0
                .replace(":\"runtime_role\"", &self.name);
            sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&sql))
                .execute(&self.owner)
                .await
                .unwrap();
            return;
        }
        if schema == "core_market_oauth" {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!("GRANT USAGE ON SCHEMA core_market_oauth TO {0}; GRANT SELECT,INSERT ON core_market_oauth.clients,core_market_oauth.requests,core_market_oauth.families,core_market_oauth.codes,core_market_oauth.tokens TO {0}; GRANT UPDATE(revoked_at) ON core_market_oauth.clients,core_market_oauth.families TO {0}; GRANT UPDATE(consumed_at) ON core_market_oauth.requests,core_market_oauth.codes,core_market_oauth.tokens TO {0}; GRANT EXECUTE ON FUNCTION core_market_oauth.scope_set(text[]) TO {0}",self.name))).execute(&self.owner).await.unwrap();
            return;
        }
        if schema == "core_console" {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!("GRANT USAGE ON SCHEMA core_console TO {0}; GRANT SELECT ON core_console.options,core_console.initialization,core_console.announcement_reads TO {0}; GRANT INSERT ON core_console.announcement_reads TO {0}; GRANT EXECUTE ON FUNCTION core_console.lock_public_options(),core_console.write_public_option(text,text) TO {0}",self.name)))
                .execute(&self.owner).await.unwrap();
            let has_display_exchange_rate: bool = sqlx::query_scalar(
                "SELECT to_regprocedure('core_console.write_display_exchange_rate(text)') IS NOT NULL",
            )
            .fetch_one(&self.owner)
            .await
            .unwrap();
            if has_display_exchange_rate {
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                    "GRANT EXECUTE ON FUNCTION core_console.write_display_exchange_rate(text) TO {}",
                    self.name
                )))
                .execute(&self.owner)
                .await
                .unwrap();
            }
            let has_network_access: bool = sqlx::query_scalar(
                "SELECT to_regprocedure('core_console.write_ip_access_rules(text)') IS NOT NULL",
            )
            .fetch_one(&self.owner)
            .await
            .unwrap();
            if has_network_access {
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                    "GRANT EXECUTE ON FUNCTION core_console.write_ip_access_rules(text) TO {}",
                    self.name
                )))
                .execute(&self.owner)
                .await
                .unwrap();
            }
            return;
        }
        if schema == "core_model" {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!("GRANT USAGE ON SCHEMA core_model TO {0}; GRANT EXECUTE ON FUNCTION core_model.checkpoint_output(text,bytea,bigint,bytea,bigint,jsonb,boolean),core_model.completed_streams_after(integer,text) TO {0}; GRANT EXECUTE ON FUNCTION public.routing_control_read(),public.routing_control_publish(jsonb,jsonb,bigint,bigint),public.routing_control_publish(jsonb,jsonb,jsonb,bigint,bigint),public.routing_control_bindings(bigint),public.routing_control_secret_read(bigint,bigint),public.routing_control_secret_create(bigint,bigint,bigint,text,bytea),public.routing_control_secret_list(bigint),public.routing_control_secret_remove(bigint,bigint,bigint) TO {0}",self.name)))
                .execute(&self.owner).await.unwrap();
            let continuity_installed: bool = sqlx::query_scalar(
                "SELECT to_regclass('core_model.responses_continuations') IS NOT NULL",
            )
            .fetch_one(&self.owner)
            .await
            .unwrap();
            if continuity_installed {
                let grants = include_str!("../../schema/responses_continuity_grants.sql")
                    .replace(":\"runtime_role\"", &self.name);
                sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&grants))
                    .execute(&self.owner)
                    .await
                    .unwrap();
            }
            return;
        }
        if schema == "core_payments" {
            let mut grants = include_str!("../../../../deployment/postgres/grant-core-runtime.sql")
                .split_once("\\if :enable_payments\n")
                .unwrap()
                .1
                .split_once("\\endif")
                .unwrap()
                .0
                .replace(":\"runtime_role\"", &self.name);
            // Older payment fixtures deliberately install only the historical
            // base schema. Fresh installations always require the full grants.
            let discounts_installed: bool = sqlx::query_scalar(
                "SELECT to_regclass('core_payments.discount_codes') IS NOT NULL",
            )
            .fetch_one(&self.owner)
            .await
            .unwrap();
            if !discounts_installed {
                let (before, rest) = grants
                    .split_once("-- BEGIN payment-discounts runtime grants\n")
                    .unwrap();
                let (_, after) = rest
                    .split_once("-- END payment-discounts runtime grants\n")
                    .unwrap();
                grants = format!("{before}{after}");
            }
            sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&grants))
                .execute(&self.owner)
                .await
                .unwrap();
            return;
        }
        let sql = match schema {
            "support_projection" => format!(
                "GRANT USAGE ON SCHEMA core_commerce TO {0}; GRANT SELECT ON core_commerce.orders TO {0}",
                self.name
            ),
            "core_assistant_tools" => format!(
                "GRANT USAGE ON SCHEMA core_assistant_tools,core_payments,core_humangrant TO {0}; GRANT SELECT,UPDATE(revision) ON core_humangrant.human_grant_gate TO {0}; GRANT SELECT ON core_payments.intents,core_payments.accepted_proofs,core_payments.refund_holds,core_payments.blocked_refunds TO {0}; GRANT SELECT,INSERT ON core_assistant_tools.confirmations TO {0}; GRANT UPDATE(nonce_sha256,state,confirmed_at,execution_receipt,execution_sha256,executed_at) ON core_assistant_tools.confirmations TO {0}; GRANT SELECT,INSERT ON core_assistant_tools.key_creation_cards TO {0}; GRANT UPDATE(nonce_sha256,ciphertext,consumed_at) ON core_assistant_tools.key_creation_cards TO {0}; GRANT EXECUTE ON FUNCTION core_assistant_tools.market_confirmation_bound(TEXT) TO {0}",
                self.name
            ),
            "core_assistant" => format!(
                r#"
              GRANT USAGE ON SCHEMA core_assistant TO {0};
              GRANT SELECT,INSERT ON core_assistant.conversations,core_assistant.grants,core_assistant.operations TO {0};
              GRANT UPDATE(revoked) ON core_assistant.grants TO {0};
              GRANT UPDATE(answer_text,completed_at,gift_receipt,gift_tool_id,gift_response_sha256) ON core_assistant.operations TO {0};
              GRANT USAGE,SELECT ON SEQUENCE core_assistant.operations_position_seq TO {0};
              GRANT SELECT ON core_assistant.agent_turns,core_assistant.agent_rounds TO {0};
              GRANT SELECT,INSERT ON core_gift.decisions,core_gift.registration_profiles,core_gift.fingerprints TO {0};
              GRANT UPDATE(claimed_at,ledger_journal_id) ON core_gift.decisions TO {0};
              GRANT UPDATE(observed_at) ON core_gift.registration_profiles TO {0};
              GRANT DELETE ON core_gift.fingerprints TO {0};
              GRANT USAGE,SELECT ON SEQUENCE core_gift.fingerprints_id_seq TO {0};
            "#,
                self.name
            ),
            "core_gift" => format!(
                r#"
              GRANT SELECT,INSERT ON core_gift.decisions,core_gift.registration_profiles,core_gift.fingerprints TO {0};
              GRANT UPDATE(claimed_at,ledger_journal_id) ON core_gift.decisions TO {0};
              GRANT UPDATE(observed_at) ON core_gift.registration_profiles TO {0};
              GRANT DELETE ON core_gift.fingerprints TO {0};
              GRANT USAGE,SELECT ON SEQUENCE core_gift.fingerprints_id_seq TO {0};
            "#,
                self.name
            ),
            "web_identity" => format!(
                r#"
              GRANT USAGE ON SCHEMA public TO {0};
              GRANT SELECT ON public.routing_active_release,public.routing_groups,public.routing_routes TO {0};
              GRANT USAGE ON SCHEMA core_charging TO {0};
              GRANT SELECT ON core_charging.budgets,core_charging.requests,core_charging.external_consumption,core_charging.budget_opening_consumption TO {0};
              GRANT INSERT,UPDATE ON core_charging.budgets TO {0};
              GRANT INSERT ON core_charging.policy_events TO {0};
              GRANT USAGE ON SEQUENCE core_charging.budgets_id_seq,core_charging.policy_events_id_seq TO {0};
              GRANT EXECUTE ON FUNCTION core_charging.committed_credits(text,bigint,bigint,bigint) TO {0};
            "#,
                self.name
            ),
            "core_charging" => format!(
                r#"
              GRANT USAGE ON SCHEMA core_charging TO {0};
              GRANT SELECT ON ALL TABLES IN SCHEMA core_charging TO {0};
              GRANT INSERT,UPDATE ON core_charging.budgets,core_charging.subscriptions,core_charging.ledger_holds TO {0};
              GRANT INSERT(id,actor_user_id,key_id,oauth_source,assistant_grant_id,assistant_sponsor_account_id,owner_account_id,payer_account_id,fingerprint,worker_digest,spec_digest,price,source_subscription_id,source_start,source_end,authorized_at,lease_until,hard_deadline,state,reserved), UPDATE(state,reserved,input_tokens,cached_tokens,output_tokens,settled,refunded,lease_until,revision,outcome) ON core_charging.requests TO {0};
              GRANT INSERT ON core_charging.budget_checks,core_charging.usage_events,core_charging.refunds,core_charging.policy_events,core_charging.ledger_commands,core_charging.external_consumption TO {0};
              GRANT UPDATE(refunded) ON core_charging.external_consumption TO {0};
              GRANT USAGE ON SEQUENCE core_charging.budgets_id_seq,core_charging.subscriptions_id_seq,core_charging.policy_events_id_seq TO {0};
              GRANT EXECUTE ON FUNCTION core_charging.period_window(text,bigint,bigint,bigint),core_charging.subscription_window(bigint,bigint),core_charging.committed_credits(text,bigint,bigint,bigint) TO {0};
            "#,
                self.name
            ),
            "core_image" => format!(
                r#"
              GRANT USAGE ON SCHEMA core_image,core_tool_market TO {0};
              GRANT SELECT,INSERT,UPDATE(state,confirmed_at,confirmation_digest,confirmation_sid,charge_id,output,output_digest,image_usage,settled_credits) ON core_image.operations TO {0};
              GRANT INSERT(image_operation_id),UPDATE(image_usage) ON core_charging.requests TO {0};
              GRANT EXECUTE ON FUNCTION core_image.valid_output(jsonb),core_image.native_counter(jsonb,numeric),core_image.native_reservation(jsonb,jsonb),core_image.valid_native_tokens(jsonb),core_image.valid_native_usage(jsonb),core_image.valid_image_usage(jsonb),core_tool_market.lock_builtin_context(text) TO {0};
              GRANT SELECT ON core_tool_market.credit_calls,core_tool_market.credit_consents,core_tool_market.credit_quotes,core_tool_market.credit_builtin_bindings TO {0};
            "#,
                self.name
            ),
            "core_events" => format!(
                r#"
              GRANT USAGE ON SCHEMA core_events TO {0};
              GRANT SELECT ON core_events.capacity TO {0};
              GRANT UPDATE(pending_events,pending_bytes) ON core_events.capacity TO {0};
              GRANT SELECT,INSERT,UPDATE ON core_events.subscriptions,core_events.outbox,core_events.deliveries,core_events.inbox TO {0};
              GRANT USAGE ON SEQUENCE core_events.outbox_id_seq TO {0};
            "#,
                self.name
            ),
            "core_commerce" => {
                include_str!("../../../../deployment/postgres/grant-core-runtime.sql")
                    .rsplit_once("\\if :enable_commerce\n")
                    .unwrap()
                    .1
                    .split_once("\\endif")
                    .unwrap()
                    .0
                    .replace(":\"runtime_role\"", &self.name)
            }
            "core_tool_market" => {
                let credit =
                    include_str!("../../../../deployment/postgres/grant-tool-market-credit.sql")
                        .replace(":\"runtime_role\"", &self.name);
                format!(
                    r#"
 GRANT USAGE ON SCHEMA core_tool_market,core_charging TO {0};
 GRANT SELECT ON core_tool_market.publishers TO {0};
 GRANT SELECT,INSERT ON core_tool_market.quotes TO {0};
 GRANT SELECT,INSERT,UPDATE(revoked,used_calls,used_amount) ON core_tool_market.approvals TO {0};
 GRANT SELECT,INSERT,UPDATE(receipt,result_hash) ON core_tool_market.calls TO {0};
 GRANT SELECT ON core_charging.budgets,core_charging.subscriptions,core_charging.requests,core_charging.external_consumption,core_charging.budget_opening_consumption,core_charging.subscription_opening_consumption TO {0};
 GRANT INSERT,UPDATE(refunded) ON core_charging.external_consumption TO {0};GRANT INSERT ON core_charging.budget_checks TO {0};
 GRANT EXECUTE ON FUNCTION core_charging.period_window(text,bigint,bigint,bigint),core_charging.subscription_window(bigint,bigint),core_charging.committed_credits(text,bigint,bigint,bigint) TO {0};
 {credit}
 "#,
                    self.name
                )
            }
            _ => panic!("unknown synthetic optional schema"),
        };
        sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&sql))
            .execute(&self.owner)
            .await
            .unwrap();
        if schema == "core_assistant_tools" {
            let weekly_installed: bool = sqlx::query_scalar(
                "SELECT to_regclass('core_weekly.weekly_discounts') IS NOT NULL",
            )
            .fetch_one(&self.owner)
            .await
            .unwrap();
            if weekly_installed {
                // Browser readiness requires these grants whenever assistant
                // tools are enabled on a schema that includes weekly decisions.
                let grants = include_str!("../../../../deployment/postgres/grant-core-runtime.sql")
                    .split_once("-- BEGIN assistant-weekly browser runtime grants\n")
                    .unwrap()
                    .1
                    .split_once("-- END assistant-weekly browser runtime grants")
                    .unwrap()
                    .0
                    .replace(":\"runtime_role\"", &self.name);
                sqlx::raw_sql(sqlx::AssertSqlSafe::<&str>(&grants))
                    .execute(&self.owner)
                    .await
                    .unwrap();
            }
        }
    }
    pub async fn cleanup(self) {
        self.pool.close().await;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "DROP OWNED BY {}; DROP ROLE {}",
            self.name, self.name
        )))
        .execute(&self.owner)
        .await
        .unwrap();
    }
}
