// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package webcompat

import (
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestRetiredSubscriptionPaymentRoutesAreAbsent(t *testing.T) {
	host, core := mountTransportHost(t, nil)
	handler := Mount(host, newAuth(t, core), nil, nil)
	if err := host.MarkReady(); err != nil {
		t.Fatal(err)
	}
	request := httptest.NewRequest(http.MethodGet, "/api/user/payments/subscriptions/orders/original", nil)
	request.Header.Set("Authorization", "Bearer "+webToken)
	response := httptest.NewRecorder()
	handler.ServeHTTP(response, request)
	if response.Code != http.StatusNotFound || core.calls != 0 {
		t.Fatalf("retired subscription route: status=%d auth=%d", response.Code, core.calls)
	}
}
