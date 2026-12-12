// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package payments

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	pb "github.com/TokenNotIncluded/lmm-api/extensions/internal/corepb"
)

type hostedFixture struct{ calls []string }

func (f *hostedFixture) Prepare(_ context.Context, user, key string, plan, channel int64) (*pb.StripeSubscriptionOrder, error) {
	f.calls = append(f.calls, "prepare")
	if user != strings.Repeat("u", 32) || key != "order-key" || plan != 9007199254740993 || channel != 12 {
		return nil, ErrInvalid
	}
	return &pb.StripeSubscriptionOrder{StateCreated: plan}, nil
}
func (f *hostedFixture) Read(_ context.Context, user, id string) (*StripePurchaseView, error) {
	f.calls = append(f.calls, "read")
	if id == "missing-order" {
		return &StripePurchaseView{}, nil
	}
	if id == "missing-view" {
		return nil, nil
	}
	return &StripePurchaseView{Order: &pb.StripeSubscriptionOrder{State: id}}, nil
}
func (f *hostedFixture) Confirm(_ context.Context, user, id string) (*StripePurchaseView, error) {
	f.calls = append(f.calls, "confirm")
	return &StripePurchaseView{Order: &pb.StripeSubscriptionOrder{State: id}, Checkout: &StripeHostedCheckout{ID: "c", URL: "https://checkout.invalid", ExpiresAt: 9007199254740993}}, nil
}
func (f *hostedFixture) Accept(_ context.Context, channel int64, r *http.Request) (*pb.StripeSubscriptionEvent, error) {
	f.calls = append(f.calls, "accept")
	if channel != 12 {
		return nil, ErrInvalid
	}
	return &pb.StripeSubscriptionEvent{EventId: "receipt"}, nil
}

func TestHostedSubscriptionHTTP(t *testing.T) {
	f := &hostedFixture{}
	mux := hostedSubscriptionMux(f)
	registerCancelRenewal(mux, func(_ context.Context, user, id string) error {
		f.calls = append(f.calls, "cancel")
		if id != "o1" || user != strings.Repeat("u", 32) {
			return ErrInvalid
		}
		return nil
	})
	const body = `{"plan_id":"9007199254740993","channel_id":"12"}`
	for _, tc := range []struct {
		method, path, data string
		keys, code         int
		want               string
	}{
		{"POST", "/orders", body, 0, 400, ""},
		{"POST", "/orders", body, 2, 400, ""},
		{"POST", "/orders", `{"plan_id":1,"channel_id":"12"}`, 1, 400, ""},
		{"POST", "/callbacks/0", "", 0, 400, ""},
		{"POST", "/orders", body, 1, 200, `"state_created":"9007199254740993"`},
		{"GET", "/orders/missing-view", "", 0, 503, ""},
		{"GET", "/orders/missing-order", "", 0, 503, ""},
		{"GET", "/orders/o1", "", 0, 200, `"checkout":null`},
		{"POST", "/orders/o1/confirm", "", 0, 200, `"expires_at":"9007199254740993"`},
		{"POST", "/orders/o1/cancel-renewal", "", 0, 202, ""},
		{"POST", "/callbacks/12", "", 0, 200, `"event_id":"receipt"`},
	} {
		r := httptest.NewRequest(tc.method, tc.path, strings.NewReader(tc.data))
		if strings.HasPrefix(tc.path, "/orders") {
			r.Header.Set("X-LMM-User-Credential", strings.Repeat("u", 32))
		}
		for range tc.keys {
			r.Header.Add("Idempotency-Key", "order-key")
		}
		w := httptest.NewRecorder()
		mux.ServeHTTP(w, r)
		validBody := json.Valid(w.Body.Bytes()) && strings.Contains(w.Body.String(), tc.want)
		if tc.code == http.StatusAccepted {
			validBody = w.Body.Len() == 0
		}
		if w.Code != tc.code || w.Header().Get("Cache-Control") != "no-store" || !validBody {
			t.Fatalf("%s %s: %d %s", tc.method, tc.path, w.Code, w.Body.String())
		}
	}
	if got := strings.Join(f.calls, ","); got != "prepare,read,read,read,confirm,cancel,accept" {
		t.Fatal(got)
	}
}

func TestHostedSubscriptionRoutesStayProviderSpecific(t *testing.T) {
	for name, handler := range map[string]http.Handler{
		"stripe":  new(StripeSubscriptions).Handler(),
		"creem":   new(CreemSubscriptions).Handler(),
		"pancake": new(PancakeSubscriptions).Handler(),
	} {
		for _, tc := range []struct {
			method, path string
			enabled      bool
		}{
			{"POST", "/orders", true}, {"GET", "/orders/id", true}, {"POST", "/orders/id/confirm", true},
			{"POST", "/orders/id/cancel-renewal", name != "pancake"}, {"GET", "/orders", name == "pancake"},
		} {
			w := httptest.NewRecorder()
			handler.ServeHTTP(w, httptest.NewRequest(tc.method, tc.path, nil))
			if tc.enabled && w.Code != http.StatusForbidden || !tc.enabled && w.Code != http.StatusNotFound && w.Code != http.StatusMethodNotAllowed {
				t.Errorf("%s %s %s: %d", name, tc.method, tc.path, w.Code)
			}
		}
	}
}
