use lmm_core::{
    config,
    identity::IdentityStore,
    lifecycle::{Admission, Lifecycle},
};
use std::{
    env,
    error::Error,
    ffi::OsString,
    io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

mod admin;
mod hex_codec;
mod public_listener_activation;

const USAGE: &str = "Usage: lmm-core [--config /absolute/core.toml] [serve | init-db | upgrade-db | upgrade-history | upgrade-offline | create-first-owner | bootstrap-user | complete-setup | install-tool-market-builtins | install-usage-receipt-index | rebuild-channel-usage | reconcile-model-usage | writeoff-model-usage | plan-admin-activation | apply-admin-activation | plan-admin-key-continuity | apply-admin-key-continuity | publish-subscription-pancake-price | schema-manifest | check-db]\n\n\
Commands:\n\
  serve           Start the core service (the default without arguments).\n\
  schema-manifest Print the compiled schema contract as JSON; accepts no config options and performs no I/O except stdout.\n\
  check-db        Read-only schema/runtime authority JSON; requires explicit --config.\n\
  init-db         Initialize a new, empty core database.\n\
  upgrade-offline Explicit native v3 schema upgrade/recovery with independent history and persistent fencing.\n\
  upgrade-history Install/query an independent history database; requires explicit authority --config and stdin JSON.\n\
  upgrade-db      Explicit offline exact-target schema upgrade; requires installer --config and bound stdin JSON.\n\
                  core-payment-gateways-v1 requires its preserved 29-component installer for the fixed 28-to-29 transition.\n\
                  core-request-operations-v1 upgrades the fixed 29-component predecessor to 31 components.\n\
                  core-functional-completion-v1 upgrades the fixed 32-component PostgreSQL 18 predecessor to 44 components.\n\
                  core-account-appeals-v1 upgrades the fixed 41-component PostgreSQL 18 predecessor to 44 components.\n\
                  core-channel-accounting-v1 upgrades the fixed 42-component PostgreSQL 18 predecessor to 44 components.\n\
                  Earlier schema revisions require their matching preserved installer and reviewed procedure.\n\
                  Additive 25->26 requires the preserved 26-component installer.\n\
                  Legacy 24->25 trust-pricing requires the preserved 25-component installer.\n\
                  core-channel-projection-v1 upgrades the fixed 43-component PostgreSQL 18 predecessor to 44 components.\n\
                  core-trust-policy-edit-v1 upgrades the fixed 44-component PostgreSQL 18 predecessor to 45 components.\n\
                  core-channel-observations-v1 upgrades the fixed 45-component PostgreSQL 18 predecessor to 46 components.\n\
  rebuild-channel-usage  Rebuild derived channel statistics offline as owner; requires explicit --config and preserves money receipts.\n\
  writeoff-model-usage  Preview or waive unresolved wallet holds as database owner; apply requires the returned confirmation digest.\n\
  create-first-owner  Create the first production owner offline from private stdin JSON; requires explicit --config and a fresh store.\n\
  bootstrap-user  Read a user_id and platform_level JSON object from stdin.\n\n\
  install-tool-market-builtins  Install the compiled tool catalog offline as installation owner.\n\n\
  complete-setup  Record setup completion offline after creating or importing root.\n\
  install-usage-receipt-index  Offline owner-only index installation; requires explicit --config.\n\
  plan-admin-activation  Read-only candidate binding for one imported admin; requires explicit --config.\n\
  apply-admin-activation Owner-only apply of one human-confirmed activation; requires explicit --config.\n\n\
  publish-subscription-pancake-price  Publish one price for an existing exact plan revision as offline owner; reads private stdin JSON.\n\
Options:\n\
  --config PATH  Read one absolute TOML file (default /etc/lmm.conf.d/core.toml).\n\
  -h, --help      Show this help without reading database configuration.\n\
  -V, --version   Show the core version.\n\n\
bootstrap-user accepts at most 4096 bytes and writes a one-time credential to\n\
stdout. Redirect that output to a private file; do not put secrets in arguments.\n\
install-usage-receipt-index reads exactly one approved prior catalog SHA256 from\n\
stdin (64 hex digits, optional LF/CRLF). Use separate installer-owner configuration\n\
after independent frozen-source review; never runtime credentials or automatic detection.\n\
plan-admin-activation and apply-admin-activation read at most 64 KiB of deny_unknown_fields\n\
JSON from stdin and print secret-free diagnostics. They never invent a human approval.";

#[derive(Clone, Copy)]
enum Command {
    Serve,
    InitDb,
    UpgradeDb,
    UpgradeHistory,
    UpgradeOffline,
    CreateFirstOwner,
    BootstrapUser,
    CompleteSetup,
    InstallToolMarketBuiltins,
    InstallUsageReceiptIndex,
    RebuildChannelUsage,
    ReconcileModelUsage,
    WriteoffModelUsage,
    PlanAdminActivation,
    ApplyAdminActivation,
    PlanAdminKeyContinuity,
    ApplyAdminKeyContinuity,
    PublishSubscriptionPancakePrice,
    SchemaManifest,
    CheckDb,
    Help,
    Version,
}

struct Arguments {
    command: Command,
    config: Option<PathBuf>,
}

const OPERATIONS: &[(&str, Command)] = &[
    ("serve", Command::Serve),
    ("init-db", Command::InitDb),
    ("upgrade-db", Command::UpgradeDb),
    ("upgrade-history", Command::UpgradeHistory),
    ("upgrade-offline", Command::UpgradeOffline),
    ("create-first-owner", Command::CreateFirstOwner),
    ("bootstrap-user", Command::BootstrapUser),
    ("complete-setup", Command::CompleteSetup),
    (
        "install-tool-market-builtins",
        Command::InstallToolMarketBuiltins,
    ),
    (
        "install-usage-receipt-index",
        Command::InstallUsageReceiptIndex,
    ),
    ("rebuild-channel-usage", Command::RebuildChannelUsage),
    ("reconcile-model-usage", Command::ReconcileModelUsage),
    ("writeoff-model-usage", Command::WriteoffModelUsage),
    ("plan-admin-activation", Command::PlanAdminActivation),
    ("apply-admin-activation", Command::ApplyAdminActivation),
    ("plan-admin-key-continuity", Command::PlanAdminKeyContinuity),
    (
        "apply-admin-key-continuity",
        Command::ApplyAdminKeyContinuity,
    ),
    (
        "publish-subscription-pancake-price",
        Command::PublishSubscriptionPancakePrice,
    ),
    ("schema-manifest", Command::SchemaManifest),
    ("check-db", Command::CheckDb),
];

fn command(args: impl IntoIterator<Item = OsString>) -> io::Result<Arguments> {
    use zclap::{Arg, Event};

    let args: Vec<_> = args.into_iter().collect();
    let bad = || io::Error::new(io::ErrorKind::InvalidInput, USAGE);
    // zclap also accepts attached values, short clusters and `--`. Keep the
    // existing exact-token grammar so new spellings cannot execute an operation.
    if args.iter().any(|arg| {
        arg.as_encoded_bytes().starts_with(b"-")
            && !matches!(
                arg.to_str(),
                Some("--config" | "-h" | "--help" | "-V" | "--version")
            )
    }) {
        return Err(bad());
    }
    let names: Vec<_> = OPERATIONS.iter().map(|(name, _)| *name).collect();
    // A single positional keeps options in one scope, before or after the
    // operation. Subcommands would reset presence/duplicate/conflict state.
    let definitions = [
        Arg::value("config"),
        Arg::flag("help").short('h').conflicts("version"),
        Arg::flag("version").short('V').conflicts("operation"),
        Arg::positional("operation").one_of(&names),
    ];
    let cli = zclap::Command::new("lmm-core").args(&definitions);
    let mut parser = cli.parse_os(&args);
    let mut operation = Command::Serve;
    let mut config = None;
    let mut help = false;
    let mut version = false;
    while let Some(event) = parser.next().map_err(|_| bad())? {
        match event {
            Event::Value {
                arg: "config",
                value,
            } => {
                let path = PathBuf::from(value);
                if !path.is_absolute() {
                    return Err(bad());
                }
                config = Some(path);
            }
            Event::Value {
                arg: "operation",
                value,
            } => {
                operation = OPERATIONS
                    .iter()
                    .find(|(name, _)| value == *name)
                    .map(|(_, command)| *command)
                    .ok_or_else(bad)?;
            }
            Event::Flag { arg: "help" } => help = true,
            Event::Flag { arg: "version" } => version = true,
            _ => return Err(bad()),
        }
    }
    parser.finish().map_err(|_| bad())?;
    Ok(Arguments {
        command: if help {
            Command::Help
        } else if version {
            Command::Version
        } else {
            operation
        },
        config,
    })
}

fn check_db_requested(args: &[OsString]) -> bool {
    let mut config_value = false;
    for arg in args {
        if config_value {
            config_value = false;
            continue;
        }
        if arg == "--config" {
            config_value = true;
            continue;
        }
        if arg == "check-db" {
            return true;
        }
    }
    false
}

fn main() -> Result<(), Box<dyn Error>> {
    let raw: Vec<_> = env::args_os().skip(1).collect();
    let checking = check_db_requested(&raw);
    let arguments = match command(raw) {
        Ok(arguments) => arguments,
        Err(_) if checking => std::process::exit(admin::invalid_check_db_arguments()),
        Err(error) => return Err(error.into()),
    };
    let operation = match arguments.command {
        Command::Help => {
            println!("{USAGE}");
            return Ok(());
        }
        Command::Version => {
            println!("lmm-core {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Command::SchemaManifest => {
            if arguments.config.is_some() {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, USAGE).into());
            }
            use std::io::Write;
            let mut output = io::stdout().lock();
            serde_json::to_writer(&mut output, &lmm_core::core_schema::schema_manifest())?;
            writeln!(output)?;
            return Ok(());
        }
        Command::CheckDb => std::process::exit(admin::check_database(arguments.config.as_deref())),
        Command::Serve => None,
        Command::ReconcileModelUsage => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "reconcile-model-usage requires explicit --config",
                )
                .into());
            }
            Some(admin::Operation::reconcile_model_usage(io::stdin().lock())?)
        }
        Command::WriteoffModelUsage => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "writeoff-model-usage requires explicit database-owner --config",
                )
                .into());
            }
            Some(admin::Operation::writeoff_model_usage(io::stdin().lock())?)
        }
        Command::InitDb => Some(admin::Operation::InitDb),
        Command::UpgradeDb => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "upgrade-db requires explicit offline installer-owner --config",
                )
                .into());
            }
            Some(admin::Operation::upgrade_database(io::stdin().lock())?)
        }
        Command::UpgradeOffline => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "upgrade-offline requires explicit offline installer --config",
                )
                .into());
            }
            Some(admin::Operation::upgrade_offline(io::stdin().lock())?)
        }
        Command::UpgradeHistory => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "upgrade-history requires explicit offline authority --config",
                )
                .into());
            }
            Some(admin::Operation::upgrade_history(io::stdin().lock())?)
        }
        Command::CreateFirstOwner => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "create-first-owner requires explicit installer-owner --config",
                )
                .into());
            }
            Some(admin::Operation::create_first_owner(io::stdin().lock())?)
        }
        Command::BootstrapUser => Some(admin::Operation::bootstrap(io::stdin().lock())?),
        Command::CompleteSetup => Some(admin::Operation::CompleteSetup),
        Command::InstallToolMarketBuiltins => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "builtin catalog installation requires explicit installer-owner --config",
                )
                .into());
            }
            Some(admin::Operation::InstallToolMarketBuiltins)
        }
        Command::InstallUsageReceiptIndex => {
            let operation = admin::Operation::usage_receipt_index(io::stdin().lock())?;
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "usage receipt index installation requires explicit installer-owner --config",
                )
                .into());
            }
            Some(operation)
        }
        Command::RebuildChannelUsage => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "rebuild-channel-usage requires explicit owner --config",
                )
                .into());
            }
            Some(admin::Operation::RebuildChannelUsage)
        }
        Command::PublishSubscriptionPancakePrice => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "publish-subscription-pancake-price requires explicit owner --config",
                )
                .into());
            }
            Some(admin::Operation::publish_subscription_pancake_price(
                io::stdin().lock(),
            )?)
        }
        Command::PlanAdminKeyContinuity | Command::ApplyAdminKeyContinuity => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "admin key continuity requires explicit owner --config",
                )
                .into());
            }
            Some(match arguments.command {
                Command::PlanAdminKeyContinuity => {
                    admin::Operation::plan_admin_key_continuity(io::stdin().lock())?
                }
                _ => admin::Operation::apply_admin_key_continuity(io::stdin().lock())?,
            })
        }
        Command::PlanAdminActivation => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "plan-admin-activation requires explicit --config",
                )
                .into());
            }
            Some(admin::Operation::plan_admin_activation(io::stdin().lock())?)
        }
        Command::ApplyAdminActivation => {
            if arguments.config.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "apply-admin-activation requires explicit --config",
                )
                .into());
            }
            Some(admin::Operation::apply_admin_activation(
                io::stdin().lock(),
            )?)
        }
    };
    config::initialize(arguments.config.as_deref())?;
    let inherited_listener = if operation.is_none() {
        public_listener_activation::take()?
    } else {
        None
    };
    // One worker and a bounded blocking pool are sufficient for the 1-core
    // profile. Password hashing remains on a separate bounded blocking worker.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(config::worker_threads()?)
        .max_blocking_threads(4)
        .enable_all()
        .build()?;
    match operation {
        Some(operation) => runtime.block_on(admin::run(operation)),
        None => runtime.block_on(run_core(inherited_listener)),
    }
}

async fn run_core(inherited_listener: Option<std::net::TcpListener>) -> Result<(), Box<dyn Error>> {
    let address = config::listen_address()?;
    let inherited_listener = inherited_listener
        .map(|listener| public_listener_activation::into_runtime(listener, address))
        .transpose()?;
    let drain_timeout = config::drain_timeout()?;
    let database_url = config::database_url()?;
    let lifecycle = Lifecycle::with_capacity(config::max_inflight()?);
    let ingress = config::ingress()?;
    let legacy_config = config::legacy_auth()?;
    let federated_auth = config::federated_auth_configured()?;
    if federated_auth && (database_url.is_none() || legacy_config.is_none()) {
        return Err(
            "federated authentication requires a database and native Web authentication".into(),
        );
    }
    let console_enabled = config::console_enabled()?;
    let mut capabilities = lmm_core::http::Capabilities::default();
    let mut public_status = lmm_core::http::PublicStatus::default();
    let mut database_pool = None;
    let mut assistant_browser_identity = None;
    let mut model_gateway = None;
    let mut humangrant_engine = None;
    let mut email_runtime = None;
    let mut notification_runtime = None;
    let mut app = lmm_core::http::router();
    if let Some(url) = database_url.as_deref() {
        let pool = config::database_pool(url).await?;
        lmm_core::runtime_database::check(
            &pool,
            lmm_core::runtime_database::RequiredCapabilities {
                models: config::setting_os("LMM_CORE_MODEL_CONFIG_FILE").is_some(),
                images: config::images_configured()?,
                events: config::setting_os("LMM_CORE_RPC_SOCKET").is_some(),
                payments: config::payments_configured(),
                commerce: config::commerce_configured(),
                directory_ads: config::directory_ads_configured(),
                assistant: config::assistant_configured(),
                assistant_agent: config::assistant_agent_configured()?,
                assistant_tools: config::assistant_tools_enabled()?,
                tool_market: config::tool_market_configured(),
                console: console_enabled,
                web_identity: legacy_config.is_some(),
                oauth2: config::oauth2_configured(),
                managed_applications: config::managed_applications_configured(),
                market_oauth: config::market_oauth_configured(),
                wallet: config::wallet_configured(),
                bounties: config::bounties_configured(),
                community: config::community_configured(),
                federated_auth,
                checkins: false,
                checkin_rewards: config::checkin_rewards_configured(),
            },
        )
        .await?;
        // Installation belongs solely to the explicit init-db command. Even a
        // valid identity-only installation cannot stand in for the whole core.
        lmm_core::core_schema::check(&pool).await?;
        let (abuse, configured_models) = config::models_and_abuse(pool.clone())?;
        let mut store = config::identity_auth(IdentityStore::from_pool(pool.clone()))?
            .with_password_slots(config::password_slots()?)?
            .with_financial_profile_enabled(legacy_config.is_some())
            .with_account_links(true)
            .with_commerce_scope_enabled(config::commerce_configured());
        store.check_federated_auth_ready().await?;
        capabilities.identity = true;
        model_gateway = configured_models;
        if let Some(gateway) = &mut model_gateway {
            gateway.verify_legacy_key_aliases().await?;
            store = store
                .with_dashboard_routing(gateway.dashboard_routing())
                .with_dashboard_images(gateway.image_service());
            // Trusted recovery keeps indeterminate upstream holds reserved.
            // A failed recovery prevents listener binding/readiness.
            gateway.recover_expired(64).await?;
            gateway.reconcile_completed_streams(64).await?;
            capabilities.models = true;
            capabilities.models_streaming = gateway.streaming_enabled();
        }
        // A Web deployment must not offer a second registration path that
        // bypasses the Web legal-consent contract.
        let native_store = if legacy_config.is_some() {
            store.clone().with_registration_enabled(false)
        } else {
            store.clone()
        };
        email_runtime = config::email_runtime(store.clone(), pool.clone())?;
        let native_routes = match &email_runtime {
            Some(mail) => {
                lmm_core::identity_http::router_with_email(native_store, mail.http.clone())
            }
            None => lmm_core::identity_http::router(native_store),
        };
        let mut routes = native_routes
            .merge(lmm_core::request_limits::router(pool.clone()))
            .merge(lmm_core::operations::router(
                lmm_core::operations::OperationsStore::new(pool.clone()),
            ))
            .merge(lmm_core::abuse::admin::router(abuse))
            .merge(lmm_core::identity::admin_users::router(
                lmm_core::identity::admin_users::AdminUsersStore::new(store.clone()),
            ));
        capabilities.admin_users_read = true;
        if let Some((humangrant, engine)) = config::humangrant(pool.clone()).await? {
            if legacy_config.is_none() {
                return Err("HumanGrant requires native Web authentication".into());
            }
            routes = routes.merge(humangrant);
            humangrant_engine = Some(engine);
            capabilities.humangrant = true;
        }
        capabilities.abuse_admin = true;
        if console_enabled {
            let console = lmm_core::console_compat::ConsoleCompat::new(pool.clone(), store.clone());
            routes = routes
                .merge(lmm_core::console_compat::router(console.clone()))
                .merge(lmm_core::subscriptions::router(pool.clone()))
                .merge(lmm_core::promotions::router(pool.clone()))
                .merge(lmm_core::promotions::red_packets::router(pool.clone()));
            notification_runtime = Some(console);
            capabilities.console = true;
        }
        if let Some(issuer) = config::market_oauth_issuer(pool.clone()).await? {
            routes = routes.merge(lmm_core::market_oauth::http::router(issuer));
        }
        assistant_browser_identity = Some(store.clone());
        let oauth2 = config::oauth2_issuer(store.clone()).await?;
        let oauth2 = oauth2.map(|issuer| {
            if let Some(gateway) = &model_gateway {
                issuer.with_catalog_surface(gateway.oauth_catalog_surface())
            } else {
                issuer
            }
        });
        if let Some(issuer) = &oauth2 {
            require_oauth_model_gateway(issuer.profile(), model_gateway.is_some())?;
            if let Some(gateway) = &mut model_gateway {
                *gateway = gateway.clone().with_oauth2_issuer(issuer.clone());
            }
            routes = routes.merge(lmm_core::oauth2_http::router(issuer.clone()));
        }
        if let Some(mut config) = legacy_config {
            if let Some(issuer) = oauth2 {
                config.auth = config.auth.with_oauth2_issuer(issuer)?;
            }
            public_status = lmm_core::http::PublicStatus {
                server_address: Some(config::setting("LMM_CORE_WEB_ORIGIN")?),
                password_login_enabled: true,
                email_verification_enabled: store.registration_email_verification_required(),
                two_factor_enabled: store.mfa_enabled(),
                passkey_login_enabled: config.auth.passkeys_enabled(),
                native_account_bindings: store.account_links_enabled(),
                registration_enabled: store.registration_enabled(),
                password_register_enabled: store.password_register_enabled(),
                oauth_register_enabled: store.oauth_register_enabled(),
                oauth_registration_disabled_methods: store
                    .oauth_registration_disabled_methods()
                    .to_vec(),
                user_agreement_enabled: config.user_agreement_enabled,
                privacy_policy_enabled: config.privacy_policy_enabled,
                google_client_id: config.auth.google_client_id(&store).map(str::to_owned),
                google_browser_callback: config
                    .auth
                    .google_browser_callback(&store)
                    .map(str::to_owned),
                github_client_id: config
                    .auth
                    .external_client_id(&store, lmm_core::identity::ExternalProvider::Github)
                    .map(str::to_owned),
                linuxdo_client_id: config
                    .auth
                    .external_client_id(&store, lmm_core::identity::ExternalProvider::LinuxDo)
                    .map(str::to_owned),
                discord_client_id: config
                    .auth
                    .external_client_id(&store, lmm_core::identity::ExternalProvider::Discord)
                    .map(str::to_owned),
                telegram_bot_name: store.telegram_bot_name().map(str::to_owned),
                federated_auth: store.federated_auth_enabled(),
            };
            if console_enabled {
                let options = lmm_core::options_http::OptionsHttp::new(
                    pool.clone(),
                    store.clone(),
                    lmm_core::options_http::RuntimeOptions {
                        server_address: config::setting("LMM_CORE_WEB_ORIGIN")?,
                        registration_enabled: store.registration_enabled(),
                        password_register_enabled: store.password_register_enabled(),
                        oauth_register_enabled: store.oauth_register_enabled(),
                        registration_disabled_methods: store
                            .oauth_registration_disabled_methods()
                            .to_vec(),
                    },
                );
                routes = routes.merge(lmm_core::options_http::router(options));
            }
            routes = routes.merge(lmm_core::topup_info_http::unconfigured_router(
                store.clone(),
            ));
            let mut wallet_history =
                lmm_core::wallet_history_read_http::WalletHistoryReadHttp::new(store.clone());
            if let Some(history) =
                lmm_core::wallet_topup_snapshot::WalletTopupHistory::installed(pool.clone()).await?
            {
                wallet_history = wallet_history.with_history(history);
            }
            routes = routes.merge(lmm_core::wallet_history_read_http::router(wallet_history));
            let affiliate = lmm_core::affiliate::Store::new(pool.clone());
            affiliate
                .check_ready()
                .await
                .map_err(|_| "affiliate claim authority unavailable")?;
            routes = routes.merge(config::affiliate_browser_router(affiliate)?);
            routes = routes.merge(match &email_runtime {
                Some(mail) => {
                    lmm_core::legacy_auth::router_with_email(store, config.auth, mail.http.clone())
                }
                None => lmm_core::legacy_auth::router(store, config.auth),
            });
            capabilities.legacy_web_auth = true;
        }
        if let Some(gateway) = &model_gateway {
            let channel_management =
                lmm_core::channel_http::ManagedChannels::recover(pool.clone(), gateway.clone())
                    .await?;
            routes = routes.merge(lmm_core::channel_http::managed_router(
                pool.clone(),
                channel_management,
            ));
            routes = routes.merge(gateway.router());
            routes = routes.merge(gateway.key_read_router(pool.clone()));
            routes = routes.merge(
                lmm_core::pricing_http::PricingHttp::from_gateway(pool.clone(), gateway).router(),
            );
            if config::image_host_configured() {
                routes = routes.merge(config::image_browser_router(gateway)?);
            }
        } else {
            routes = routes
                .merge(lmm_core::native_key_read::router(pool.clone()))
                .merge(lmm_core::pricing_http::PricingHttp::unavailable(pool.clone()).router());
        }
        if config::directory_ads_configured() {
            routes = routes.merge(config::directory_ads_browser_router(
                lmm_core::directory_ads::Store::new(pool.clone()),
            )?);
        }
        if config::wallet_configured() {
            let wallet = lmm_core::wallet::Store::new(pool.clone());
            wallet
                .check_ready()
                .await
                .map_err(|_| "wallet schema or runtime authority unavailable")?;
            routes = routes.merge(config::wallet_browser_router(wallet)?);
        }
        if config::bounties_configured() {
            let store = lmm_core::bounties::BountyStore::from_pool(pool.clone());
            store
                .check_ready()
                .await
                .map_err(|_| "bounty schema or runtime authority unavailable")?;
            routes = routes.merge(config::bounties_browser_router(store)?);
        }
        if config::ssmcp_relay_configured() {
            routes = routes.merge(lmm_core::ssmcp_relay::browser_router(pool.clone()));
        }
        // The final readiness router is assembled after the optional RPC checks.
        app = routes;
        database_pool = Some(pool);
    } else if config::assistant_configured()
        || config::tool_market_configured()
        || config::support_projection_configured()
        || config::wallet_configured()
        || config::bounties_configured()
        || config::image_host_configured()
        || config::community_configured()
        || config::hero_sms_configured()
        || legacy_config.is_some()
        || config::identity_database_required()?
        || console_enabled
        || config::payments_configured()
        || config::commerce_configured()
        || config::setting_os("LMM_CORE_MODEL_CONFIG_FILE").is_some()
        || config::setting_os("LMM_CORE_MODEL_LOCAL_HTTP").is_some()
        || config::setting_os("LMM_CORE_ABUSE_CREDENTIAL_CONFIG_FILE").is_some()
    {
        return Err("Web authentication and model configuration require a core database".into());
    }
    let (stop, stopped) = tokio::sync::watch::channel(false);
    // RPC remains usable while accepted public requests and completions drain.
    #[cfg(unix)]
    let (rpc_stop, rpc_stopped) = tokio::sync::watch::channel(false);
    #[cfg(unix)]
    let mut assistant_drain = None;
    if config::checkin_rewards_configured() && database_url.is_none() {
        return Err("reward funding requires the Core database".into());
    }
    #[cfg(unix)]
    let rpc = match (
        config::setting_os("LMM_CORE_RPC_SOCKET"),
        config::setting_os("LMM_CORE_RPC_TOKEN_FILE"),
    ) {
        (None, None) => None,
        (Some(socket), Some(token_file)) => {
            let token = config::service_token(std::path::Path::new(&token_file))?;
            let store = match database_url.as_deref() {
                Some(url) => Some(lmm_core::internal_rpc::readonly_store(url).await?),
                None => None,
            };
            let mut server = lmm_core::internal_rpc::RpcServer::bind_with_group(
                std::path::Path::new(&socket),
                &token,
                store,
                config::rpc_shared_group()?,
            )?;
            if let Some(url) = database_url.as_deref() {
                let events = lmm_core::events::EventStore::connect(url).await?;
                server = server.with_events(events, "extensions")?;
                capabilities.events = true;
                let financial = config::financial_rpcs(url, &token).await?;
                if let Some(assistant) =
                    config::assistant_rpc(url, model_gateway.as_ref(), &token).await?
                {
                    let assistant = if console_enabled {
                        let subscription_orders =
                            financial.epay_subscriptions.as_ref().is_some_and(|s| {
                                s.features()
                                    .iter()
                                    .any(|f| f == "subscriptions.epay.orders")
                            });
                        assistant
                            .with_plan_offers(financial.payments.clone(), subscription_orders)
                            .await?
                    } else {
                        assistant
                    };
                    assistant_drain = Some(assistant.clone());
                    server = server.with_assistant(assistant);
                }
                if let Some(subscriptions) = financial.epay_subscriptions {
                    if console_enabled {
                        app = app.merge(subscriptions.price_router());
                    }
                    server = server.with_epay_subscriptions(subscriptions);
                }
                if let Some(payments) = financial.payments {
                    if console_enabled {
                        app = app.merge(payments.configuration_router());
                    }
                    server = server.with_payments(payments);
                    capabilities.payments = true;
                }
                if let Some(ads) = financial.directory_ads {
                    server = server.with_directory_ads(ads);
                }
                if let Some(ledger) = financial.checkin_ledger {
                    server = server.with_checkin_ledger(ledger);
                }
                if let Some(commerce) = financial.commerce {
                    server = server.with_commerce(commerce);
                    capabilities.commerce = true;
                }
            }
            Some(server)
        }
        _ => return Err("configure both RPC socket and service credential file".into()),
    };
    #[cfg(unix)]
    if rpc.is_none()
        && (config::payments_configured()
            || config::commerce_configured()
            || config::assistant_configured()
            || config::checkin_rewards_configured())
    {
        return Err("financial RPC configuration requires the private RPC listener".into());
    }
    #[cfg(not(unix))]
    if config::setting_os("LMM_CORE_RPC_SOCKET").is_some()
        || config::setting_os("LMM_CORE_RPC_TOKEN_FILE").is_some()
        || config::payments_configured()
        || config::commerce_configured()
        || config::assistant_configured()
        || config::checkin_rewards_configured()
        || config::tool_market_configured()
        || config::support_projection_configured()
        || config::wallet_configured()
        || config::bounties_configured()
        || config::image_host_configured()
        || config::community_configured()
        || config::hero_sms_configured()
        || config::ssmcp_relay_configured()
    {
        return Err("internal RPC requires a Unix socket on this release".into());
    }
    #[cfg(unix)]
    let tool_market_server = match database_url.as_deref() {
        Some(url) => {
            config::tool_market_server(url, model_gateway.as_ref(), assistant_drain.as_ref())
                .await?
        }
        None if config::tool_market_configured()
            || config::support_projection_configured()
            || config::wallet_configured()
            || config::bounties_configured()
            || config::image_host_configured()
            || config::community_configured()
            || config::hero_sms_configured()
            || config::ssmcp_relay_configured() =>
        {
            return Err("private services require the Core database".into());
        }
        None => None,
    };
    #[cfg(unix)]
    let browser_assistant = assistant_drain.as_ref();
    #[cfg(not(unix))]
    let browser_assistant = None;
    #[cfg(unix)]
    if let (Some(gateway), Some(assistant)) = (model_gateway.as_ref(), browser_assistant) {
        app = app.merge(lmm_core::channel_http::assistant_model_settings(
            gateway.clone(),
            assistant.model_policy(),
        ));
    }
    if let (Some(pool), Some(identity)) = (&database_pool, assistant_browser_identity)
        && let Some(confirmations) =
            config::assistant_tools_browser_router(pool.clone(), identity, browser_assistant)?
    {
        app = app.merge(confirmations);
        capabilities.weekly_discounts = true;
    }
    let rpc_running = Arc::new(AtomicBool::new(false));
    let models_healthy = Arc::new(AtomicBool::new(true));
    if let Some(pool) = &database_pool {
        let rpc_status = capabilities.events.then(|| rpc_running.clone());
        app = lmm_core::http::configured_router_with_runtime_status(
            pool.clone(),
            capabilities,
            rpc_status,
            capabilities.models.then(|| models_healthy.clone()),
            public_status,
        )
        .merge(app);
    }
    let listener = match inherited_listener {
        Some(listener) => listener,
        None => tokio::net::TcpListener::bind(address).await?,
    };
    let (operations_stop, operations_stopped) = tokio::sync::watch::channel(false);
    let operations_task = if let Some(pool) = &database_pool {
        let reporter = lmm_core::operations::Heartbeat::new(
            pool.clone(),
            config::setting("LMM_CORE_INSTANCE").ok(),
        )?;
        let lifecycle = lifecycle.clone();
        let models = if capabilities.models {
            models_healthy.clone()
        } else {
            Arc::new(AtomicBool::new(false))
        };
        let rpc = rpc_running.clone();
        Some(tokio::spawn(async move {
            reporter
                .run(lifecycle, models, rpc, operations_stopped)
                .await
        }))
    } else {
        None
    };
    let health_task = model_gateway.clone().map(|gateway| {
        let stop = stopped.clone();
        tokio::spawn(async move { gateway.run_route_health(stop).await })
    });
    let recovery_task = model_gateway.clone().map(|gateway| {
        let mut stopped = stopped.clone();
        let healthy = models_healthy.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = interval.tick() => {},
                    _ = stopped.changed() => break,
                }
                if *stopped.borrow() {
                    break;
                }
                // Finish accepted reconciliation transactions even if shutdown
                // arrives. Partial provider evidence never releases a hold.
                let recovered = gateway.recover_expired(64).await;
                let reconciled = gateway.reconcile_completed_streams(64).await;
                let available = recovered.is_ok() && reconciled.is_ok();
                healthy.store(available, Ordering::Release);
                if !available {
                    eprintln!("synthetic model recovery unavailable; model readiness withheld");
                }
            }
        })
    });
    #[cfg(unix)]
    let rpc_task = rpc.map(|server| {
        let stopped = rpc_stopped;
        let rpc_running = rpc_running.clone();
        rpc_running.store(true, Ordering::Release);
        tokio::spawn(async move {
            if server.serve(stopped).await.is_err() {
                eprintln!("internal RPC stopped; public core remains independent");
            }
            rpc_running.store(false, Ordering::Release);
        })
    });
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    app = app.layer(axum::middleware::from_fn(
        lmm_core::http::request_body_deadline,
    ));
    app = app.layer(axum::middleware::from_fn_with_state(
        Admission::new(lifecycle.clone(), ingress),
        lmm_core::lifecycle::admit,
    ));
    // Apply network policy before lifecycle admission and public handlers.
    if let Some(pool) = &database_pool {
        app = lmm_core::network_access::NetworkAccess::new(
            capabilities.console.then(|| pool.clone()),
            config::network_access_config()?,
        )?
        .protect(app);
    }
    if let Some(edge) = config::edge_access_config()? {
        let pool = database_pool
            .clone()
            .ok_or("edge access requires a database")?;
        app = lmm_core::edge_access::EdgeAccess::new(pool, edge)
            .await?
            .protect(app);
    }
    // Outermost: see the final status, and mask query credentials before stderr.
    app = app.layer(axum::middleware::from_fn(
        lmm_core::log_redact::log_redacted_request_target,
    ));
    // All enabled components and listener binds have succeeded. The health body
    // lists capabilities; model readiness has its own explicit endpoint.
    assert!(lifecycle.mark_ready());
    let notification_task = notification_runtime.map(|console| {
        let stopped = stopped.clone();
        tokio::spawn(async move { console.run_notifications(stopped).await })
    });
    let email_mail_task = email_runtime.map(|mail| {
        let stopped = stopped.clone();
        tokio::spawn(async move { mail.outbox.run(&mail.mailer, stopped).await })
    });
    let humangrant_mail_task = humangrant_engine
        .filter(|engine| engine.mail.is_some())
        .map(|engine| lmm_core::humangrant::mail::spawn_worker(engine, stopped.clone()));
    #[cfg(unix)]
    let tool_market_task = tool_market_server.map(|server| {
        let stopped = stopped.clone();
        tokio::spawn(async move { server.serve(stopped).await })
    });

    let signal_lifecycle = lifecycle.clone();
    let signal_stop = stop.clone();
    let signal_gateway = model_gateway.clone();
    #[cfg(unix)]
    let signal_assistant = assistant_drain.clone();
    let signal = tokio::spawn(async move {
        #[cfg(unix)]
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
        signal_lifecycle.begin_drain();
        #[cfg(unix)]
        if let Some(assistant) = signal_assistant {
            assistant.close_admission();
        }
        let _ = signal_stop.send(true);
        if let Some(gateway) = signal_gateway {
            // Stop admission and cancel an overlong upstream after the grace
            // period. Never abort an accepted financial finalizer.
            gateway.drain(drain_timeout).await;
        }
    });
    eprintln!(
        "lmm-core {} listening on {}; identity={}, legacy_web_auth={}, console={}, synthetic_models={}, streaming={}, events={}, test_payments_rpc={}, commerce_rpc={}",
        env!("CARGO_PKG_VERSION"),
        address,
        capabilities.identity,
        capabilities.legacy_web_auth,
        capabilities.console,
        capabilities.models,
        capabilities.models_streaming,
        capabilities.events,
        capabilities.payments,
        capabilities.commerce,
    );
    let mut public_stop = stopped;
    // Deliberately no total timeout on a future model/SSE stream here.
    let result = lmm_core::public_server::serve(listener, app, async move {
        if !*public_stop.borrow() {
            let _ = public_stop.changed().await;
        }
    })
    .await;
    lifecycle.begin_drain();
    let _ = stop.send(true);
    if let Some(gateway) = &model_gateway {
        while gateway.drain(Duration::from_secs(5)).await.remaining != 0 {
            eprintln!("waiting for durable model finalizers");
        }
    }
    #[cfg(unix)]
    if let Some(assistant) = assistant_drain {
        while !assistant.drain(Duration::from_secs(5)).await {
            eprintln!("waiting for durable assistant finalizers");
        }
    }
    // HTTP EOF/cancellation is not proof that asynchronous completion is done.
    // Completion tasks must own a WorkLease and write their durable outcome.
    lifecycle.wait_idle().await;
    let _ = operations_stop.send(true);
    if let Some(task) = operations_task {
        let _ = task.await;
    }
    if let Some(task) = health_task {
        let _ = task.await;
    }
    if let Some(task) = recovery_task {
        let _ = task.await;
    }
    if let Some(task) = notification_task {
        task.await?;
    }
    if let Some(task) = humangrant_mail_task {
        task.await?;
    }
    if let Some(task) = email_mail_task {
        task.await?;
    }
    #[cfg(unix)]
    {
        let _ = rpc_stop.send(true);
        if let Some(task) = rpc_task {
            task.await?;
        }
    }
    #[cfg(unix)]
    if let Some(task) = tool_market_task {
        task.await??;
    }
    if let Some(pool) = database_pool {
        pool.close().await;
    }
    signal.abort();
    result?;
    Ok(())
}

fn require_oauth_model_gateway(
    profile: &lmm_core::identity::grants::LmmProfile,
    available: bool,
) -> Result<(), &'static str> {
    if !available {
        if profile.pi_budget_limit().is_some() {
            return Err("Pi delegation requires actual model gateway");
        }
        if lmm_core::identity::grants::PROVIDER_CLIENTS
            .iter()
            .any(|(client, _)| profile.model_budget_limit(client).is_some())
        {
            return Err("public model providers require actual model gateway");
        }
        if profile.model_budget_limit("lmm-cc-switch").is_some()
            || profile.model_budget_limit("lmm-magpie").is_some()
        {
            return Err("managed applications require actual model gateway");
        }
    }
    Ok(())
}

#[cfg(test)]
mod check_db_parser_tests {
    use super::*;
    #[test]
    fn oauth_model_clients_fail_closed_without_an_actual_gateway() {
        let profile = || {
            lmm_core::identity::grants::LmmProfile::new(
                "https://startup.example.test",
                vec!["allowed".into()],
            )
            .unwrap()
        };
        assert!(require_oauth_model_gateway(&profile(), false).is_ok());
        for (client, _) in lmm_core::identity::grants::PROVIDER_CLIENTS {
            let provider = profile().with_provider_budget_limit(client, 100).unwrap();
            assert!(require_oauth_model_gateway(&provider, false).is_err());
            assert!(require_oauth_model_gateway(&provider, true).is_ok());
        }
        for profile in [
            profile().with_pi_budget_limit(100).unwrap(),
            profile().with_managed_budget_limit(100).unwrap(),
            profile().with_magpie_budget_limit(100).unwrap(),
            profile()
                .with_pi_budget_limit(100)
                .unwrap()
                .with_managed_budget_limit(100)
                .unwrap(),
        ] {
            assert!(require_oauth_model_gateway(&profile, false).is_err());
            assert!(require_oauth_model_gateway(&profile, true).is_ok());
        }
    }
    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }
    #[test]
    fn grammar_rejects_extensions_duplicates_and_conflicts_even_with_help() {
        for input in [
            vec!["--config=/private/core.toml", "init-db"],
            vec!["--", "init-db"],
            vec!["-hV"],
            vec!["-"],
            vec!["unknown"],
            vec!["--help", "unknown"],
            vec!["--help", "-h"],
            vec!["--version", "-V"],
            vec!["--help", "--version"],
            vec!["--version", "--help"],
            vec!["serve", "--version"],
            vec!["--version", "serve"],
            vec!["--legacy-env"],
            vec!["--legacy-env", "--help"],
            vec!["--legacy-env", "--version"],
            vec!["--legacy-env", "--legacy-env"],
            vec!["--config", "/a", "--config", "/b"],
            vec!["--config", "/a", "--legacy-env"],
            vec!["--legacy-env", "--config", "/a"],
            vec!["--help", "--config", "relative"],
            vec!["--config"],
        ] {
            assert!(command(args(&input)).is_err(), "{input:?}");
        }
    }

    #[test]
    fn all_operations_keep_config_positions_and_help_override() {
        for &(name, _) in OPERATIONS {
            for input in [
                vec![name, "--config", "/private/core.toml"],
                vec!["--config", "/private/core.toml", name],
            ] {
                let parsed = command(args(&input)).unwrap();
                assert_eq!(parsed.config, Some(PathBuf::from("/private/core.toml")));
                assert!(!matches!(parsed.command, Command::Help | Command::Version));
            }
            for input in [vec![name, "--help"], vec!["-h", name]] {
                assert!(matches!(
                    command(args(&input)).unwrap().command,
                    Command::Help
                ));
            }
            assert!(command(args(&[name, name])).is_err());
        }
        for flag in ["-V", "--version"] {
            assert!(matches!(
                command(args(&[flag])).unwrap().command,
                Command::Version
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn config_preserves_non_utf8_absolute_paths() {
        use std::os::unix::ffi::OsStringExt;
        let path = OsString::from_vec(b"/private/core-\xff.toml".to_vec());
        for input in [
            vec![
                OsString::from("--config"),
                path.clone(),
                OsString::from("check-db"),
            ],
            vec![
                OsString::from("check-db"),
                OsString::from("--config"),
                path.clone(),
            ],
        ] {
            assert!(check_db_requested(&input));
            let parsed = command(input).unwrap();
            assert!(matches!(parsed.command, Command::CheckDb));
            assert_eq!(parsed.config, Some(PathBuf::from(&path)));
        }
    }

    #[test]
    fn retired_owner_commands_are_unknown_even_with_config_or_help() {
        for name in [
            "seed-checkin-history",
            "publish-checkin-policy",
            "trust-policy-editor",
        ] {
            for input in [
                vec![name],
                vec![name, "--config", "/private/owner.toml"],
                vec!["--config", "/private/owner.toml", name],
                vec![name, "--help"],
            ] {
                assert!(command(args(&input)).is_err(), "{input:?}");
            }
            assert!(!USAGE.contains(name));
        }
    }
    #[test]
    fn owner_pancake_command_accepts_explicit_config_and_rejects_duplicates() {
        let parsed = command(args(&[
            "publish-subscription-pancake-price",
            "--config",
            "/private/owner.toml",
        ]))
        .unwrap();
        assert!(matches!(
            parsed.command,
            Command::PublishSubscriptionPancakePrice
        ));
        assert_eq!(parsed.config, Some(PathBuf::from("/private/owner.toml")));
        assert!(command(args(&["publish-subscription-pancake-price", "serve"])).is_err());
        assert!(
            command(args(&[
                "--legacy-env",
                "--config",
                "/private/owner.toml",
                "publish-subscription-pancake-price"
            ]))
            .is_err()
        );
    }
    #[test]
    fn check_db_is_explicit_and_accepts_both_config_positions() {
        for input in [
            args(&["--config", "/private/runtime.toml", "check-db"]),
            args(&["check-db", "--config", "/private/runtime.toml"]),
        ] {
            let v = command(input).unwrap();
            assert!(matches!(v.command, Command::CheckDb));
            assert_eq!(v.config, Some(PathBuf::from("/private/runtime.toml")));
        }
        let v = command(args(&["check-db"])).unwrap();
        assert!(matches!(v.command, Command::CheckDb));
        assert!(v.config.is_none());
    }
    #[test]
    fn upgrade_db_parser_is_explicit_and_rejects_multiple_operations() {
        for input in [
            args(&["upgrade-db", "--config", "/private/owner.toml"]),
            args(&["--config", "/private/owner.toml", "upgrade-db"]),
        ] {
            let value = command(input).unwrap();
            assert!(matches!(value.command, Command::UpgradeDb));
            assert_eq!(value.config, Some(PathBuf::from("/private/owner.toml")));
        }
        for input in [
            args(&["serve", "upgrade-db"]),
            args(&["upgrade-db", "init-db"]),
            args(&["upgrade-db", "--config", "relative.toml"]),
        ] {
            assert!(command(input).is_err());
        }
    }
    #[test]
    fn check_db_never_implicitly_selects_serve_or_accepts_extra_commands() {
        for input in [
            args(&["check-db", "serve"]),
            args(&["serve", "check-db"]),
            args(&["check-db", "--config", "relative.toml"]),
            args(&["check-db", "--unknown"]),
        ] {
            assert!(command(input).is_err());
        }
        assert!(matches!(
            command(args(&[])).unwrap().command,
            Command::Serve
        ));
        assert!(!check_db_requested(&args(&[
            "--config", "check-db", "serve"
        ])));
    }
}
