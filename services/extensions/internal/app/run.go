// Package app assembles the Go extension process. It has no core database,
// identity authority, wallet, model routing, or schema-upgrade entry point.
package app

import (
	"context"
	"errors"
	"fmt"
	"net"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"strings"
	"syscall"
	"time"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/composition"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/coreclient"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/edgecontext"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/legal"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/operations"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/webcompat"
)

func Run() error {
	if len(os.Args) > 1 && os.Args[1] == "--check-extore-plugin" {
		return checkExtorePlugin(os.Args[2:], os.Stdout)
	}
	path, err := configPath(os.Args[1:])
	if err != nil {
		return err
	}
	if err = validateEnvironment(os.Getenv); err != nil {
		return err
	}
	cfg, err := LoadConfig(path)
	if err != nil {
		return err
	}
	credential, err := readHostCredential(cfg.Host.TokenFile)
	if err != nil {
		return err
	}
	socket, tokenFile := cfg.Core.Socket, cfg.Core.IdentityTokenFile
	if (socket == "") != (tokenFile == "") {
		return errors.New("configure both core RPC socket and credential file")
	}
	var defaults []string
	if socket != "" {
		defaults = []string{"identity"}
	}
	selected, err := composition.SelectModules(strings.Join(cfg.Host.Modules, ","), defaults)
	if err != nil {
		return err
	}
	var scripts *operations.ScriptConfig
	if cfg.Scripts.Root != "" || cfg.Scripts.Manifest != nil {
		manifest := make([]operations.ReviewedScript, len(cfg.Scripts.Manifest))
		for i, entry := range cfg.Scripts.Manifest {
			manifest[i] = operations.ReviewedScript{Name: entry.Name, SHA256: entry.SHA256}
		}
		scripts = &operations.ScriptConfig{Root: cfg.Scripts.Root, Manifest: manifest}
	}
	policies, err := legal.Load(cfg.Legal.ConfigFile)
	if err != nil {
		return err
	}
	// Assemble the registry before serving requests that consult its live state.
	var pluginManager *modules.PluginManager
	runtime, err := composition.New(context.Background(), composition.Config{
		DevRel:   cfg.DevRel,
		GitStore: cfg.GitStore,
		GitForum: cfg.GitForum,
		PluginEnabled: func(name string) bool {
			return pluginManager != nil && pluginManager.IsEnabled(name)
		},
		Checkins: composition.StorageConfig{Component: "checkins", URLFile: cfg.Checkins.DatabaseURLFile, Database: cfg.Checkins.DatabaseName}, CheckinTokenFile: cfg.Core.CheckinTokenFile,
		HeroSMSSocket: cfg.HeroSMS.CoreSocket, HeroSMSTokenFile: cfg.HeroSMS.CoreTokenFile,
		MarketReviewSocket: cfg.MarketReview.CoreSocket, MarketReviewTokenFile: cfg.MarketReview.CoreTokenFile, MarketReviewSettingsFile: cfg.MarketReview.SettingsFile,
		Selected: selected, Socket: socket, TokenFile: tokenFile, HostCredential: credential,
		SupportCustomerSocket: cfg.SupportCustomers.CoreSocket, SupportCustomerTokenFile: cfg.SupportCustomers.CoreTokenFile, SupportNoteKeyFile: cfg.SupportCustomers.NoteKeyFile,
		LocalHTTP: cfg.Host.LocalHTTP, HostListen: cfg.Host.Listen, HostPublicOrigin: cfg.Host.PublicOrigin,
		SSMCPRelay:                 cfg.SSMCPRelay,
		ToolMarketCorePublicOrigin: cfg.ToolMarket.CorePublicOrigin,
		ToolMarketBuiltins:         cfg.ToolMarket.Builtins.composition(),
		ToolMarketWitnessSocket:    cfg.ToolMarket.FixedWitnessSocket, ToolMarketWitnessTokenFile: cfg.ToolMarket.FixedWitnessTokenFile,
		ToolMarket: composition.StorageConfig{Component: "toolmarket", URLFile: cfg.ToolMarket.DatabaseURLFile, Database: cfg.ToolMarket.DatabaseName}, ToolMarketKeyFile: cfg.ToolMarket.EncryptionKeyFile, ToolMarketMeteringFile: cfg.ToolMarket.MeteringConfigFile, ToolMarketCallbackURL: cfg.ToolMarket.CallbackURL, ToolMarketSocket: cfg.ToolMarket.CoreSocket, ToolMarketTokenFile: cfg.ToolMarket.CoreTokenFile,
		CommerceTokenFile:       cfg.Core.CommerceTokenFile,
		DirectoryAdTokenFile:    cfg.Core.DirectoryAdTokenFile,
		AssistantHumanSupport:   cfg.Assistant.HumanSupport || cfg.Assistant.AgentRequired,
		HumanSupportOnly:        true,
		PaymentTokenFile:        cfg.Core.PaymentTokenFile,
		PaymentConfigFile:       cfg.Payments.ConfigFile,
		PaymentCallbacksEnabled: cfg.Payments.CallbacksEnabled,
		Payments:                composition.StorageConfig{Component: "payments", URLFile: cfg.Payments.DatabaseURLFile, Database: cfg.Payments.DatabaseName},
		Store:                   composition.StorageConfig{Component: "store", URLFile: cfg.Store.DatabaseURLFile, Database: cfg.Store.DatabaseName},
		StorePickupMail:         cfg.Store.PickupMail,
		StoreStockKeyFile:       cfg.Store.StockKeyFile,
		StoreExtoreKeyFile:      cfg.Store.ExtoreKeyFile,
		StoreExtoreRedirectURI:  cfg.Store.ExtoreRedirectURI,
		StoreExtorePlugin:       cfg.Store.ExtorePlugin,
		Support:                 composition.StorageConfig{Component: "support", URLFile: cfg.Support.DatabaseURLFile, Database: cfg.Support.DatabaseName},
		Assistant:               composition.StorageConfig{Component: "assistant", URLFile: cfg.Assistant.DatabaseURLFile, Database: cfg.Assistant.DatabaseName}, AssistantCursorKeyFile: cfg.Assistant.CursorKeyFile,
		Operations: composition.StorageConfig{Component: "operations", URLFile: cfg.Operations.DatabaseURLFile, Database: cfg.Operations.DatabaseName}, Scripts: scripts, ScriptRepositoryKeyFile: cfg.Scripts.RepositoryKeyFile,
		UserReadTokenFile: cfg.Core.UserReadTokenFile,
		UserReadSocket:    cfg.Core.UserReadSocket,
		Acquisition:       composition.StorageConfig{Component: "acquisition", URLFile: cfg.Acquisition.DatabaseURLFile, Database: cfg.Acquisition.DatabaseName},
		Community:         composition.StorageConfig{Component: "community", URLFile: cfg.Community.DatabaseURLFile, Database: cfg.Community.DatabaseName},
	})
	if err != nil {
		return err
	}
	defer runtime.Close()
	var auth *webcompat.Authenticator
	// A public-only DevRel reader has no Core identity client. Other Web modules
	// retain their live Core authorization, and management fails closed without it.
	if (cfg.Host.WebCompat && (runtime.DevRel == nil || runtime.Client != nil)) || runtime.Operations != nil || runtime.Community != nil || runtime.Acquisition != nil || runtime.GitForum != nil || runtime.GitStore != nil {
		auth, err = webcompat.NewAuthenticator(runtime.Client, credential)
		if err != nil {
			return err
		}
	}
	if runtime.Operations != nil {
		runtime.Modules = append(runtime.Modules, webcompat.NewOperationsModule(auth, runtime.Operations))
	}
	if runtime.Community != nil {
		runtime.Modules = append(runtime.Modules, webcompat.NewCommunityModule(auth, runtime.Community))
	}
	if runtime.Acquisition != nil {
		runtime.Modules = append(runtime.Modules, webcompat.NewAcquisitionModule(auth, runtime.Acquisition))
	}

	var devRelHandler http.Handler
	if runtime.DevRel != nil {
		devRelHandler = runtime.DevRel.Handler()
	}
	var gitStoreHandler, gitStorePaymentsHandler http.Handler
	if runtime.GitStore != nil {
		gitStoreHandler, err = webcompat.NewGitStoreHandler(auth, runtime.GitStore, cfg.Host.PublicOrigin)
		if err != nil {
			return err
		}
		gitStorePaymentsHandler = webcompat.NewGitStorePaymentsHandler(auth, runtime.GitStore, runtime.GitStoreFunds, cfg.Host.PublicOrigin)
		runtime.Modules = append(runtime.Modules, webcompat.NewGitStoreModule(gitStoreHandler))
	}

	var gitForumHandler http.Handler
	if runtime.GitForum != nil {
		gitForumHandler, err = webcompat.NewGitForumHandler(auth, runtime.GitForum, cfg.Host.PublicOrigin)
		if err != nil {
			return err
		}
		runtime.Modules = append(runtime.Modules, webcompat.NewGitForumModule(gitForumHandler))
	}

	host, err := modules.NewHostWithLimit(runtime.Modules, credential, cfg.Host.MaxInFlight)
	if err != nil {
		return err
	}
	pluginManager, err = modules.NewPluginManager(host, runtime.Modules, cfg.Host.PluginStateFile, runtime.ModuleDescriptors()...)
	if err != nil {
		return err
	}
	if err := runtime.RegisterMarketProviders(pluginManager.IsEnabled); err != nil {
		return err
	}
	var api http.Handler = host
	var builtinHTTP webcompat.BuiltinHTTP
	if cfg.Host.WebCompat && runtime.Builtins != nil {
		builtinHTTP, err = webcompat.NewBuiltinHTTP(auth, runtime.Builtins.Wallet, runtime.Builtins.Bounties, cfg.Host.PublicOrigin, cfg.Host.LocalHTTP)
		if err != nil {
			return err
		}
	}
	if cfg.Host.WebCompat {
		if runtime.Store == nil && runtime.HumanSupport == nil && runtime.Operations == nil && runtime.Payments == nil && runtime.ToolMarket == nil && runtime.Community == nil && runtime.Acquisition == nil && runtime.Checkins == nil && runtime.HeroSMS == nil && runtime.MarketReview == nil && runtime.GitForum == nil && runtime.GitStore == nil && runtime.DevRel == nil {
			return errors.New("Web compatibility requires an assembled Web module")
		}
		ssmcpStore, err := store.NewSSMCPStore(runtime.Store, cfg.Store.SSMCPSKUs)
		if err != nil {
			return errors.New("cannot assemble SSMCP store bindings")
		}
		presetDirectory := walletPresetDirectory(os.Getenv("STATE_DIRECTORY"), cfg.Host.PluginStateFile, cfg.Payments.ConfigFile)
		api = webcompat.Mount(host, auth, runtime.Store, runtime.Support, webcompat.AdditionalServices{DevRel: devRelHandler, GitStore: gitStoreHandler, GitStorePayments: gitStorePaymentsHandler, GitForum: gitForumHandler, SSMCPStore: ssmcpStore, SSMCPRelay: runtime.SSMCPRelay, Checkins: runtime.Checkins, HeroSMS: runtime.HeroSMS, MarketReview: runtime.MarketReview, Builtins: builtinHTTP, ToolMarket: runtime.ToolMarket, ToolMarketMCP: runtime.ToolMarketMCP, HumanSupport: runtime.HumanSupport, Operations: runtime.Operations, Payments: webcompat.NewPaymentStatusReader(runtime.Payments), PaymentCheckout: runtime.Payments, WalletPresetDirectory: presetDirectory, PaymentPortal: runtime.Payments, PancakeAdmin: runtime.PancakeAdmin, EPayAdmin: runtime.EPayAdmin, ProviderGateways: runtime.ProviderGateways, Plugins: pluginManager, Community: runtime.Community, Acquisition: runtime.Acquisition})
	}
	handler := listenerHandler(policies, api)
	if cfg.Payments.CallbacksEnabled {
		handler = mountPaymentCallbacks(host, runtime.Payments.WebhookHandler(), handler)
		if runtime.PancakeWalletRecovery != nil {
			handler = mountLegacyPancakeCallbacks(host, runtime.PancakeWalletRecovery.LegacyWebhookHandler(runtime.Payments, cfg.Payments.ExternalLegacyPancakeOwners...), handler)
		}
	}
	address := cfg.Host.Listen
	if address == "" {
		address = "0.0.0.0:8081"
	}
	server := newHTTPServer(address, handler)
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	listener, err := listenHTTP(address)
	if err != nil {
		return fmt.Errorf("bind extension listener: %w", err)
	}
	defer listener.Close()
	if err := ctx.Err(); err != nil {
		return err
	}
	return serveAndDrain(ctx, server, listener, host, func(work context.Context) {
		runtime.StartWorkers(work, host)
	}, 30*time.Second)
}

// Bound ordinary response writes so a peer that stops reading cannot retain an
// admitted permit indefinitely. Streaming handlers must maintain their own
// per-write deadlines through ResponseController.
// This is a socket deadline, not cancellation of business work or a rollback.
// @mark extensions.http-write-deadline role=implementation
func newHTTPServer(address string, handler http.Handler) *http.Server {
	return &http.Server{
		Addr: address, Handler: handler,
		ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 30 * time.Second,
		WriteTimeout: 30 * time.Second,
		IdleTimeout:  time.Minute, MaxHeaderBytes: 16 << 10,
	}
}

type drainingHost interface {
	MarkReady() error
	BeginDrain()
	Wait(context.Context) error
}

// serveAndDrain must not return until every admitted permit is released: its
// caller closes module storage on return. Shutdown deadlines bound graceful HTTP
// shutdown, not the lifetime of resources still owned by admitted work.
func serveAndDrain(ctx context.Context, server *http.Server, listener net.Listener, host drainingHost, startWorkers func(context.Context), timeout time.Duration) (runErr error) {
	work, cancelWork := context.WithCancel(context.Background())
	defer cancelWork()
	server.BaseContext = func(net.Listener) context.Context { return work }
	if err := ctx.Err(); err != nil {
		return err
	}
	if err := host.MarkReady(); err != nil {
		return err
	}
	defer func() {
		host.BeginDrain()
		cancelWork()
		runErr = errors.Join(runErr, server.Close())
		// A fresh, unbounded join is intentional. Closing connections or timing
		// out does not join handlers; a stuck permit must not trigger pool closure.
		runErr = errors.Join(runErr, host.Wait(context.Background()))
	}()
	startWorkers(work)
	result := make(chan error, 1)
	go func() { result <- server.Serve(listener) }()
	select {
	case err := <-result:
		if !errors.Is(err, http.ErrServerClosed) {
			return err
		}
		return nil
	case <-ctx.Done():
		host.BeginDrain()
		shutdown, cancel := context.WithTimeout(context.Background(), timeout)
		defer cancel()
		if err := server.Shutdown(shutdown); err != nil {
			return errors.Join(err, server.Close())
		}
		if err := host.Wait(shutdown); err != nil {
			return err
		}
		err := <-result
		if !errors.Is(err, http.ErrServerClosed) {
			return err
		}
		return nil
	}
}

// listenerHandler guards the actual listener entry before either the legal or
// host mux can canonicalize a script path, even without Web compatibility.
func listenerHandler(policies *legal.Handler, api http.Handler) http.Handler {
	return edgecontext.Capture(webcompat.OperationsGuard(policies.Mount(api)))
}

func readHostCredential(path string) ([]byte, error) {
	return coreclient.ReadTokenFile(path)
}

// systemd grants the service user write access to StateDirectory even with
// ProtectSystem=strict. Standalone hosts can use the plugin state directory.
func walletPresetDirectory(stateDirectories, pluginState, paymentConfig string) string {
	for _, dir := range filepath.SplitList(stateDirectories) {
		if filepath.IsAbs(dir) {
			return dir
		}
	}
	for _, file := range []string{pluginState, paymentConfig} {
		if filepath.IsAbs(file) {
			return filepath.Dir(file)
		}
	}
	return ""
}
