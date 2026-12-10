// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package webcompat

import (
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

func TestStoreMainlandRoutesOnlyForwardAuthenticatedAdminOperations(t *testing.T) {
	const path = "/api/store/admin/mainland-products"
	const body = `{"product_ids":["wallet-topup"],"revision":"0"}`
	for _, tc := range []struct {
		method, query, token, raw, action string
		status                            int
	}{
		{"GET", "", "", "", "", 401},
		{"PUT", "", "", body, "", 401},
		{"GET", "?product_id=other", webToken, "", "", 422},
		{"PUT", "", webToken, "", "", 422},
		{"PUT", "", webToken, `{"revision":"0","revision":"1","product_ids":[]}`, "", 422},
		{"GET", "", webToken, "", "mainland_products", 200},
		{"PUT", "", webToken, body, "save_mainland_products", 200},
	} {
		service := newStoreLegacyTransportFake()
		r := httptest.NewRequest(tc.method, path+tc.query, strings.NewReader(tc.raw))
		if tc.token != "" {
			r.Header.Set("Authorization", "Bearer "+tc.token)
		}
		rec := httptest.NewRecorder()
		storeTransportMux(t, &authCore{}, service).ServeHTTP(rec, r)
		if rec.Code != tc.status {
			t.Fatalf("%s %s: got %d want %d", tc.method, tc.query, rec.Code, tc.status)
		}
		if tc.action == "" {
			if len(service.requests) != 0 {
				t.Fatal("unexpected call", service.requests)
			}
			continue
		}
		if len(service.requests) != 1 || service.requests[0].Action != tc.action || string(service.requests[0].Body) != tc.raw ||
			service.token != webToken || service.actor != (store.Account{Kind: "personal", ID: 17}) {
			t.Fatal(service.requests, service.actor)
		}
	}
}
