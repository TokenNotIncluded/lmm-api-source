// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package webcompat

import (
	"context"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

type ssmcpStorePort struct {
	calls   int
	token   string
	actor   store.Account
	request store.LegacyRequest
}

func (p *ssmcpStorePort) Execute(_ context.Context, token string, actor store.Account, request store.LegacyRequest) (any, error) {
	p.calls++
	p.token, p.actor, p.request = token, actor, request
	return map[string]any{"action": request.Action}, nil
}
func ssmcpHTTP(t *testing.T, port SSMCPStoreService, method, path, token, body string, guest bool) *httptest.ResponseRecorder {
	t.Helper()
	mux := http.NewServeMux()
	RegisterSSMCPStore(mux, newAuth(t, &authCore{}), port)
	r := httptest.NewRequest(method, path, strings.NewReader(body))
	if token != "" {
		r.Header.Set("Authorization", "Bearer "+token)
	}
	if guest {
		r.Header.Set("X-Store-Guest", "synthetic-guest")
	}
	r.Header.Set("X-LMM-User-ID", "99")
	w := httptest.NewRecorder()
	mux.ServeHTTP(w, r)
	return w
}
func TestSSMCPStoreHTTPVerifiesSessionBeforeBodyAndDomain(t *testing.T) {
	for _, token := range []string{"", hostToken} {
		p := &ssmcpStorePort{}
		w := ssmcpHTTP(t, p, "POST", "/api/ssmcp/store/orders", token, "invalid json", false)
		if w.Code != 401 || p.calls != 0 {
			t.Fatal(w.Code, p.calls)
		}
	}
	p := &ssmcpStorePort{}
	w := ssmcpHTTP(t, p, "POST", "/api/ssmcp/store/orders", webToken, `{"request_key":"one"}`, false)
	if w.Code != 200 || p.calls != 1 || p.token != webToken || p.actor != (store.Account{Kind: "personal", ID: 17}) || p.request.Action != "create_order" {
		t.Fatal(w.Code, p)
	}
}
func TestSSMCPStoreHTTPRejectsGuestSellerAndMalformedRequests(t *testing.T) {
	for _, tc := range []struct {
		method, path, body string
		guest              bool
		want               int
	}{
		{"GET", "/api/ssmcp/store/products", "", true, 403},
		{"GET", "/api/ssmcp/store/my/orders?role=seller", "", false, 403},
		{"GET", "/api/ssmcp/store/products?user_id=99", "", false, 422},
		{"POST", "/api/ssmcp/store/orders", `{"quantity":1,"quantity":2}`, false, 422},
		{"POST", "/api/ssmcp/store/orders", strings.Repeat("x", 9000), false, 422},
		{"POST", "/api/ssmcp/store/orders/id/refunds/refund/decision", `{}`, false, 404},
		{"POST", "/api/ssmcp/store/orders/id/refunds/proactive", `{}`, false, 404},
		{"GET", "/api/ssmcp/store/my/products", "", false, 404},
		{"POST", "/api/ssmcp/store/products", `{}`, false, 405},
	} {
		p := &ssmcpStorePort{}
		w := ssmcpHTTP(t, p, tc.method, tc.path, webToken, tc.body, tc.guest)
		if w.Code != tc.want || p.calls != 0 {
			t.Fatalf("%s %s: status=%d calls=%d body=%s", tc.method, tc.path, w.Code, p.calls, w.Body.String())
		}
	}
}
func TestSSMCPStoreHTTPRegistersOnlyBuyerCheckoutContract(t *testing.T) {
	for _, tc := range []struct{ method, path, body, action string }{
		{"GET", "config", "", "config"}, {"GET", "products", "", "catalogue"}, {"GET", "products/product", "", "product"}, {"GET", "products/product/terms", "", "product_terms"},
		{"GET", "payments/settings", "", "payment_settings"}, {"GET", "disclaimer", "", "disclaimer"}, {"POST", "disclaimer/accept", `{}`, "accept_disclaimer"},
		{"GET", "my/orders?role=buyer", "", "my_orders"}, {"GET", "orders/by-request-key/request", "", "by_request_key"}, {"GET", "orders/order", "", "get_order"},
		{"POST", "orders/order/pay", `{}`, "pay_order"}, {"POST", "orders/order/cancel", `{}`, "cancel_order"}, {"POST", "orders/order/reconcile", `{}`, "reconcile_order"},
		{"GET", "orders/order/refunds", "", "refunds"}, {"POST", "orders/order/refunds", `{}`, "request_refund"}, {"POST", "orders/order/refunds/refund/cancel", `{}`, "cancel_refund"},
	} {
		p := &ssmcpStorePort{}
		w := ssmcpHTTP(t, p, tc.method, "/api/ssmcp/store/"+tc.path, webToken, tc.body, false)
		if w.Code != 200 || p.calls != 1 || p.request.Action != tc.action {
			t.Fatal(tc, w.Code, p)
		}
		if w.Header().Get("Cache-Control") != "no-store" {
			t.Fatal("private response is cacheable")
		}
	}
	var unavailable *store.SSMCPStore
	w := ssmcpHTTP(t, unavailable, "GET", "/api/ssmcp/store/config", webToken, "", false)
	if w.Code != 503 {
		t.Fatal(w.Code)
	}
}

func TestMainlandOnlyPublishedCatalogueIsPublic(t *testing.T) {
	for _, path := range []string{"products", "products/item"} {
		port := &ssmcpStorePort{}
		w := ssmcpHTTP(t, port, "GET", "/api/ssmcp/store/"+path, "", "", false)
		if w.Code != 200 || port.actor != (store.Account{}) || port.calls != 1 {
			t.Fatal(w.Code, port)
		}
		w = ssmcpHTTP(t, port, "GET", "/api/ssmcp/store/"+path, hostToken, "", false)
		if w.Code != 401 || port.calls != 1 {
			t.Fatal(w.Code, port)
		}
	}
	for _, path := range []string{"my/orders?role=buyer", "config", "payments/settings", "products/item/terms"} {
		w := ssmcpHTTP(t, &ssmcpStorePort{}, "GET", "/api/ssmcp/store/"+path, "", "", false)
		if w.Code != 401 {
			t.Fatal(path, w.Code)
		}
	}
}

func TestSSMCPStoreHTTPBuyerPickup(t *testing.T) {
	order := strings.Repeat("a", 64)
	token := order + "." + strings.Repeat("b", 64)
	for _, tc := range []struct{ method, path, body, action, id string }{
		{"GET", "orders/" + order + "/pickup-link", "", "pickup_link", order},
		{"GET", "claim/" + token, "", "claim_metadata", token},
		{"POST", "claim/" + token, `{"pickup_code":"synthetic-code"}`, "claim", token},
	} {
		path := "/api/ssmcp/store/" + tc.path
		port := &ssmcpStorePort{}
		w := ssmcpHTTP(t, port, tc.method, path, "", tc.body, false)
		if w.Code != 401 || port.calls != 0 {
			t.Fatal(tc.action, w.Code, port.calls)
		}
		w = ssmcpHTTP(t, port, tc.method, path, webToken, tc.body, true)
		if w.Code != 403 || port.calls != 0 {
			t.Fatal(tc.action, w.Code, port.calls)
		}
		w = ssmcpHTTP(t, port, tc.method, path+"?order_id=other", webToken, tc.body, false)
		if w.Code != 422 || port.calls != 0 {
			t.Fatal(tc.action, w.Code, port.calls)
		}
		w = ssmcpHTTP(t, port, tc.method, path, webToken, tc.body, false)
		if w.Code != 200 || w.Header().Get("Cache-Control") != "no-store" || port.calls != 1 || port.actor != (store.Account{Kind: "personal", ID: 17}) || port.token != webToken || port.request.Action != tc.action || port.request.ID != tc.id || string(port.request.Body) != tc.body {
			t.Fatal(tc.action, w.Code, port.calls)
		}
	}
	for _, body := range []string{"", `{"pickup_code":"a","pickup_code":"b"}`, strings.Repeat("x", 4097)} {
		port := &ssmcpStorePort{}
		w := ssmcpHTTP(t, port, "POST", "/api/ssmcp/store/claim/"+token, webToken, body, false)
		if w.Code != 422 || port.calls != 0 {
			t.Fatal(w.Code, port.calls)
		}
	}
}
