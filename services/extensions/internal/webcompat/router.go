// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package webcompat

import (
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/ssmcprelay"
	"net/http"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/acquisition"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/checkins"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/community"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/herosms"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/marketreview"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/operations"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/payments"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

// Mount keeps interactive Web traffic separate from the service-token module
// API while sharing its admission/drain lifecycle. It never upgrades the host
// credential into user authority.
type AdditionalServices struct {
	GitStore              http.Handler
	GitStorePayments      http.Handler
	DevRel                http.Handler
	GitForum              http.Handler
	SSMCPStore            SSMCPStoreService
	SSMCPRelay            *ssmcprelay.Service
	Checkins              *checkins.Service
	HeroSMS               *herosms.Service
	MarketReview          *marketreview.Engine
	Builtins              BuiltinHTTP
	ToolMarketMCP         http.Handler
	Assistant             AssistantHistory
	AssistantChat         AssistantChat
	AssistantServices     http.Handler
	HumanSupport          AssistantSupport
	ToolMarket            ToolMarketService
	Operations            *operations.Service
	Payments              PaymentStatusReader
	WalletPresetDirectory string
	PaymentCheckout       PaymentCheckoutService
	PaymentPortal         PaymentPortal
	PancakeAdmin          PancakeAdmin
	EPayAdmin             EPayAdmin
	ProviderGateways      *payments.ProviderGatewayConfiguration
	Plugins               PluginController
	Community             *community.Service
	Acquisition           *acquisition.Service
}

// @mark extensions.admission role=consumer
func Mount(host *modules.Host, auth *Authenticator, catalogue StoreService, support SupportService, optional ...AdditionalServices) http.Handler {
	mux := http.NewServeMux()
	var additional AdditionalServices
	if len(optional) == 1 {
		additional = optional[0]
	}
	routes := routeRegistry{mux: mux, host: host, plugins: additional.Plugins}
	RegisterStore(routes.forPlugins("store"), auth, catalogue)
	RegisterSSMCPStore(routes.forPlugins("store"), auth, additional.SSMCPStore)
	RegisterSupport(routes.forPlugins("support"), auth, support)
	var operationsService *operations.Service
	var paymentReader PaymentStatusReader
	var paymentCheckout PaymentCheckoutService
	var paymentPortal PaymentPortal
	if len(optional) == 1 {
		if additional.GitStore != nil {
			routes.forPlugins("gitstore").Handle("/api/gitstore/", http.StripPrefix("/api/gitstore", additional.GitStore))
		}
		if additional.GitStorePayments != nil {
			routes.forPlugins("gitstore").Handle("/api/git-store/", http.StripPrefix("/api/git-store", additional.GitStorePayments))
		}
		if additional.GitForum != nil {
			routes.forPlugins("gitforum").Handle("/api/gitforum/", http.StripPrefix("/api/gitforum", additional.GitForum))
		}
		if additional.DevRel != nil {
			routes.forPlugins("devrel").Handle("/api/devrel/", http.StripPrefix("/api/devrel", additional.DevRel))
		}
		RegisterHeroSMS(routes.forPlugins("hero-sms"), auth, additional.HeroSMS)
		RegisterMarketAIReview(routes.forPlugins("store", "toolmarket"), auth, additional.MarketReview)
		registerProductAIReviews(routes.forPlugins("store"), auth, catalogue)
		registerToolAIReviews(routes.forPlugins("toolmarket"), auth, additional.ToolMarket)
		RegisterSSMCPRelay(routes.forPlugins("ssmcpd"), auth, additional.SSMCPRelay)
		RegisterBuiltinHTTP(routes.forPlugins("toolmarket"), additional.Builtins)
		if !store.Missing(additional.ToolMarketMCP) {
			routes.forPlugins("toolmarket").Handle("/mcp/market", additional.ToolMarketMCP)
			routes.forPlugins("toolmarket").Handle("/mcp/market/", additional.ToolMarketMCP)
		}
		operationsService = additional.Operations
		paymentReader = additional.Payments
		paymentCheckout = additional.PaymentCheckout
		paymentPortal = additional.PaymentPortal
		RegisterPaymentPortal(routes, auth, paymentPortal)
		RegisterPancakeAdmin(routes, auth, additional.PancakeAdmin)
		RegisterEPayAdmin(routes, auth, additional.EPayAdmin)
		registerProviderGatewayConfiguration(routes, auth, additional.ProviderGateways)
		if !store.Missing(additional.Assistant) {
			RegisterAssistant(routes.forPlugins("assistant"), auth, additional.Assistant, additional.AssistantChat)
		}
		assistantSupport := additional.HumanSupport
		if store.Missing(assistantSupport) {
			assistantSupport, _ = additional.AssistantServices.(AssistantSupport)
		}
		if !store.Missing(additional.HumanSupport) {
			RegisterAssistantSupport(routes, auth, additional.HumanSupport)
		} else if !store.Missing(assistantSupport) {
			RegisterAssistantSupport(routes.forPlugins("assistant"), auth, assistantSupport)
		}
		if !store.Missing(additional.AssistantServices) {
			handler := additional.AssistantServices
			routes.forPlugins("assistant").Handle("/api/assistant/services/", http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if _, err := auth.Verify(r.Context(), r); err != nil {
					Respond(w, nil, err)
					return
				}
				handler.ServeHTTP(w, r)
			}))
		}
		if !store.Missing(additional.ToolMarket) {
			RegisterToolMarket(routes.forPlugins("toolmarket"), auth, additional.ToolMarket)
		}
		if !store.Missing(additional.Plugins) {
			RegisterPlugins(routes, auth, additional.Plugins)
		}
		if additional.Checkins != nil {
			additional.Checkins.Register(routes.forPlugins("checkins"))
		}
		RegisterCommunity(routes.forPlugins("community"), auth, additional.Community)
		RegisterAcquisition(routes.forPlugins("acquisition"), auth, additional.Acquisition)
	}
	RegisterCheckinSettings(routes.forPlugins(), auth, additional.Checkins, additional.Plugins)
	RegisterOperations(routes.forPlugins("operations"), auth, operationsService)
	RegisterPayments(routes, auth, paymentReader)
	RegisterPaymentCheckout(routes, auth, paymentCheckout, paymentPortal, payments.WalletPresets{Directory: additional.WalletPresetDirectory})
	// Forward only the host's own namespaces so its fallback cannot swallow
	// method-not-allowed responses from registered Web routes.
	mux.Handle("/extensions/v1/", host)
	mux.Handle("/health/", host)
	return OperationsGuard(mux)
}
