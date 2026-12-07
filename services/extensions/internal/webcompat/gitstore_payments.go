// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package webcompat

import (
	"errors"
	"io"
	"mime"
	"net/http"
	"net/url"
	"strings"

	"github.com/LIghtJUNction/gitstore"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/gitstorefunds"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

// NewGitStorePaymentsHandler exposes only seller configuration and signed
// provider notification. It has no client-facing "mark paid" operation.
func NewGitStorePaymentsHandler(auth *Authenticator, service *gitstore.Service, funds *gitstorefunds.Bridge, origin string) http.Handler {
	mux := http.NewServeMux()
	merchant := gitStoreOriginGuard(origin, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if auth == nil || service == nil || funds == nil {
			Respond(w, nil, store.ErrPaymentUnavailable)
			return
		}
		if r.URL.RawQuery != "" {
			Respond(w, nil, store.ErrInvalid)
			return
		}
		if _, err := auth.Verify(r.Context(), r); err != nil {
			Respond(w, nil, err)
			return
		}
		credential := strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer ")
		if r.Method == http.MethodGet || r.Method == http.MethodHead {
			result, err := funds.Merchant(r.Context(), credential)
			Respond(w, result, gitStorePaymentError(err))
			return
		}
		contentType, _, err := mime.ParseMediaType(r.Header.Get("Content-Type"))
		if err != nil || contentType != "application/json" {
			Respond(w, nil, store.ErrInvalid)
			return
		}
		raw, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 16384))
		if err != nil {
			Respond(w, nil, store.ErrInvalid)
			return
		}
		defer clear(raw)
		result, err := funds.ConfigureMerchant(r.Context(), credential, raw)
		Respond(w, result, gitStorePaymentError(err))
	}))
	mux.Handle("GET /merchant/payment", merchant)
	mux.Handle("PUT /merchant/payment", merchant)
	callback := func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		w.Header().Set("X-Content-Type-Options", "nosniff")
		fail := func(code int) { w.WriteHeader(code); _, _ = io.WriteString(w, "fail") }
		if service == nil || funds == nil {
			fail(http.StatusServiceUnavailable)
			return
		}
		var payload []byte
		if r.Method == http.MethodGet {
			if len(r.URL.RawQuery) > 32768 {
				fail(http.StatusBadRequest)
				return
			}
			payload = []byte(r.URL.RawQuery)
		} else {
			if r.URL.RawQuery != "" {
				fail(http.StatusBadRequest)
				return
			}
			contentType, _, err := mime.ParseMediaType(r.Header.Get("Content-Type"))
			if err != nil || contentType != "application/x-www-form-urlencoded" {
				fail(http.StatusBadRequest)
				return
			}
			payload, err = io.ReadAll(http.MaxBytesReader(w, r.Body, 32768))
			if err != nil {
				fail(http.StatusBadRequest)
				return
			}
		}
		defer clear(payload)
		values, err := url.ParseQuery(string(payload))
		if err != nil || len(values) == 0 || len(values) > 32 {
			fail(http.StatusBadRequest)
			return
		}
		for _, entries := range values {
			if len(entries) != 1 {
				fail(http.StatusBadRequest)
				return
			}
		}
		orderID, ok := strings.CutPrefix(values.Get("out_trade_no"), "gitstore_")
		if !ok || !gitStoreOrderID(orderID) {
			fail(http.StatusBadRequest)
			return
		}
		signature := []byte(values.Get("sign"))
		defer clear(signature)
		receipt, err := funds.AdmitEpay(r.Context(), orderID, payload, signature)
		if err != nil || receipt.Outcome != "succeeded" {
			fail(http.StatusBadRequest)
			return
		}
		_, err = service.ConfirmPayment(r.Context(), orderID, receipt)
		if err != nil && !errors.Is(err, gitstore.ErrPaymentPending) {
			fail(http.StatusServiceUnavailable)
			return
		}
		// Core has durably accepted the proof. Pending delivery or settlement
		// is resumed from that same grant by the bounded recovery worker.
		w.WriteHeader(http.StatusOK)
		_, _ = io.WriteString(w, "success")
	}
	mux.HandleFunc("GET /payment/epay/notify", callback)
	mux.HandleFunc("POST /payment/epay/notify", callback)
	return mux
}

func gitStoreOrderID(value string) bool {
	if len(value) != 64 {
		return false
	}
	for _, char := range value {
		if !(char >= '0' && char <= '9' || char >= 'a' && char <= 'f') {
			return false
		}
	}
	return true
}

func gitStorePaymentError(err error) error {
	switch {
	case err == nil:
		return nil
	case errors.Is(err, gitstore.ErrUnauthorized):
		return store.ErrUnauthorized
	case errors.Is(err, gitstore.ErrForbidden):
		return store.ErrForbidden
	case errors.Is(err, gitstore.ErrInvalid):
		return store.ErrInvalid
	case errors.Is(err, gitstore.ErrConflict):
		return store.ErrConflict
	case errors.Is(err, gitstore.ErrNotFound):
		return store.ErrNotFound
	default:
		return store.ErrPaymentUnavailable
	}
}
