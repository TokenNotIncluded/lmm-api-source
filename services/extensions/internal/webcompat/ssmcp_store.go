// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package webcompat

import (
	"context"
	"net/http"
	"strings"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

type SSMCPStoreService interface {
	Execute(context.Context, string, store.Account, store.LegacyRequest) (any, error)
}

// This is a buyer-only route table, not a second mount of the complete store.
func RegisterSSMCPStore(mux RouteRegistrar, auth *Authenticator, service SSMCPStoreService) {
	routes := []storeWebRoute{
		{pattern: "GET /api/ssmcp/store/config", action: "config"},
		{pattern: "GET /api/ssmcp/store/products", action: "catalogue", page: true},
		{pattern: "GET /api/ssmcp/store/products/{id}", action: "product"},
		{pattern: "GET /api/ssmcp/store/products/{id}/terms", action: "product_terms"},
		{pattern: "GET /api/ssmcp/store/payments/settings", action: "payment_settings"},
		{pattern: "GET /api/ssmcp/store/disclaimer", action: "disclaimer"},
		{pattern: "POST /api/ssmcp/store/disclaimer/accept", action: "accept_disclaimer", bodyLimit: 4 << 10, requiredBody: true},
		{pattern: "POST /api/ssmcp/store/orders", action: "create_order", bodyLimit: 8 << 10, requiredBody: true},
		{pattern: "GET /api/ssmcp/store/my/orders", action: "my_orders", page: true, role: true},
		{pattern: "GET /api/ssmcp/store/orders/by-request-key/{id}", action: "by_request_key"},
		{pattern: "GET /api/ssmcp/store/orders/{id}", action: "get_order"},
		{pattern: "POST /api/ssmcp/store/orders/{id}/pay", action: "pay_order", bodyLimit: 4 << 10, requiredBody: true},
		{pattern: "POST /api/ssmcp/store/orders/{id}/cancel", action: "cancel_order", bodyLimit: 4 << 10},
		{pattern: "POST /api/ssmcp/store/orders/{id}/reconcile", action: "reconcile_order", bodyLimit: 4 << 10},
		{pattern: "GET /api/ssmcp/store/orders/{id}/{read_action}"},
		{pattern: "GET /api/ssmcp/store/claim/{token}", action: "claim_metadata"},
		{pattern: "POST /api/ssmcp/store/claim/{token}", action: "claim", bodyLimit: 4 << 10, requiredBody: true},
		{pattern: "POST /api/ssmcp/store/orders/{id}/refunds", action: "request_refund", bodyLimit: 64 << 10, requiredBody: true},
		{pattern: "POST /api/ssmcp/store/orders/{id}/refunds/{child_id}/cancel", action: "cancel_refund", bodyLimit: 4 << 10, requiredBody: true},
	}
	for _, route := range routes {
		mux.HandleFunc(route.pattern, func(w http.ResponseWriter, r *http.Request) {
			// One read-action segment avoids ServeMux ambiguity with by-request-key/{id}.
			route := route
			if route.action == "" {
				switch r.PathValue("read_action") {
				case "pickup-link":
					route.action = "pickup_link"
				case "refunds":
					route.action = "refunds"
				default:
					http.NotFound(w, r)
					return
				}
			}
			var actor store.Account
			allowAnonymous := route.action == "catalogue" || route.action == "product"
			for key := range r.Header {
				if strings.EqualFold(key, "Authorization") {
					allowAnonymous = false
				}
			}
			if !allowAnonymous {
				self, err := auth.Verify(r.Context(), r)
				if err != nil {
					Respond(w, nil, err)
					return
				}
				actor = store.Account{Kind: "personal", ID: self.GetUserId()}
			}
			if store.Missing(service) {
				Respond(w, nil, store.ErrUnavailable)
				return
			}
			// No guest credential, seller role or caller-provided user can broaden
			// this surface, including when a valid personal session is present.
			for key := range r.Header {
				if strings.EqualFold(key, "X-Store-Guest") {
					Respond(w, nil, store.ErrForbidden)
					return
				}
			}
			request, err := storeLegacyQuery(r, route)
			if err != nil {
				Respond(w, nil, err)
				return
			}
			if route.action == "claim_metadata" || route.action == "claim" {
				// The domain resolves legacy aliases and checks the embedded order.
				request.ID = r.PathValue("token")
			}
			if route.action == "my_orders" && request.Role != "buyer" {
				Respond(w, nil, store.ErrForbidden)
				return
			}
			if route.bodyLimit > 0 {
				request.Body, err = storeBody(w, r, route.bodyLimit, route.requiredBody)
				if err != nil {
					Respond(w, nil, err)
					return
				}
			}
			value, err := service.Execute(r.Context(), bearer(r), actor, request)
			Respond(w, value, err)
		})
	}
}
