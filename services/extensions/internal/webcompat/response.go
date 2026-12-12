package webcompat

import (
	"encoding/json"
	"errors"
	"net/http"
	"net/url"
	"strconv"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

// Encode before committing the status. Each module keeps its public error contract.
func writeWebJSON(w http.ResponseWriter, status int, body any, failureStatus int, failureBody string) {
	data, err := json.Marshal(body)
	if err != nil {
		status, data = failureStatus, []byte(failureBody)
	}
	writeJSONBytes(w, status, data)
}

func writeJSONBytes(w http.ResponseWriter, status int, data []byte) {
	h := w.Header()
	h.Set("Content-Type", "application/json; charset=utf-8")
	h.Set("X-Content-Type-Options", "nosniff")
	// Payment configuration and portal links carry an explicit private policy.
	if policy := h.Get("Cache-Control"); policy != "no-store, private" && policy != "private, no-store" {
		h.Set("Cache-Control", "no-store")
	}
	w.WriteHeader(status)
	_, _ = w.Write(append(data, '\n'))
}

// Respond preserves the legacy success/message/data envelope. Errors are
// allowlisted domain mappings; database and provider error strings stay private.
func Respond(w http.ResponseWriter, value any, err error) {
	code := http.StatusOK
	body := map[string]any{"success": true, "message": "", "data": value}
	if err != nil {
		var label, message string
		code, label, message = responseError(err)
		if errors.Is(err, store.ErrRateLimited) {
			w.Header().Set("Retry-After", "60")
		}
		body = map[string]any{"success": false, "code": label, "message": message}
		var terms *store.TermsUpdatedError
		if errors.As(err, &terms) {
			body["request_key"] = terms.RequestKey
			body["order_created"] = false
		}
		if errors.Is(err, store.ErrPending) {
			body["data"] = value
		}
	}
	writeWebJSON(w, code, body, http.StatusInternalServerError,
		`{"success":false,"code":"STORE_UNAVAILABLE","message":"The shop could not complete this request."}`)
}

func responseError(err error) (int, string, string) {
	var terms *store.TermsUpdatedError
	switch {
	case errors.Is(err, modules.ErrSaturated):
		return http.StatusServiceUnavailable, "EXTENSION_BUSY", "The extension service is busy. Retry shortly."
	case errors.Is(err, modules.ErrNotAccepting):
		return http.StatusServiceUnavailable, "EXTENSION_NOT_ACCEPTING", "The extension service is not accepting new work."
	case errors.As(err, &terms):
		return http.StatusConflict, "STORE_TERMS_UPDATED", "The seller terms changed before this order was created. Read and accept the current terms."
	case errors.Is(err, store.ErrSellerTermsNotConfigured):
		return http.StatusConflict, "STORE_SELLER_TERMS_NOT_CONFIGURED", "Configure seller terms before publishing or relisting this product."
	case errors.Is(err, store.ErrSellerTermsRequired):
		return http.StatusConflict, "STORE_SELLER_TERMS_REQUIRED", "Read and accept the current seller terms before ordering."
	case errors.Is(err, store.ErrDisclaimerRequired):
		return http.StatusConflict, "STORE_DISCLAIMER_REQUIRED", "Read and accept the current merchant disclaimer before ordering."
	case errors.Is(err, store.ErrRateLimited):
		return http.StatusTooManyRequests, "STORE_RATE_LIMITED", "Please wait before sending another request."
	case errors.Is(err, store.ErrUnauthorized):
		return http.StatusUnauthorized, "STORE_LOGIN_REQUIRED", "Sign in before ordering this product."
	case errors.Is(err, store.ErrForbidden):
		return http.StatusForbidden, "STORE_ACCESS_DENIED", "This shop operation is not available to this account."
	case errors.Is(err, store.ErrNotFound):
		return http.StatusNotFound, "STORE_NOT_FOUND", "The shop item or order was not found."
	case errors.Is(err, store.ErrInvalid):
		return http.StatusUnprocessableEntity, "STORE_INVALID_INPUT", "Please check the shop information and amounts."
	case errors.Is(err, store.ErrConflict):
		return http.StatusConflict, "STORE_CONFLICT", "The order or product state has changed. Please refresh."
	case errors.Is(err, store.ErrSoldOut):
		return http.StatusConflict, "STORE_OUT_OF_STOCK", "The product has insufficient available stock."
	case errors.Is(err, store.ErrPurchaseLimit):
		return http.StatusConflict, "STORE_PURCHASE_LIMIT", "This quantity exceeds the product purchase limit."
	case errors.Is(err, store.ErrPaymentUnavailable):
		return http.StatusServiceUnavailable, "STORE_PAYMENT_UNAVAILABLE", "Shop payments are currently unavailable."
	case errors.Is(err, store.ErrPending):
		return http.StatusAccepted, "STORE_PAYMENT_PENDING", "The payment result is pending. Read the existing order before trying again."
	case errors.Is(err, store.ErrUnavailable):
		return http.StatusServiceUnavailable, "STORE_UNAVAILABLE", "The shop could not complete this request."
	default:
		return http.StatusInternalServerError, "STORE_UNAVAILABLE", "The shop could not complete this request."
	}
}

// Query keys and multiplicity have already been checked by the route.
func pageParams(query url.Values, defaultLimit, maxOffset int, invalid error) (int, int, error) {
	offset, limit := 0, defaultLimit
	var err error
	if query.Has("offset") {
		offset, err = strconv.Atoi(query.Get("offset"))
		if err != nil {
			return 0, 0, invalid
		}
	}
	if query.Has("limit") {
		limit, err = strconv.Atoi(query.Get("limit"))
		if err != nil {
			return 0, 0, invalid
		}
	}
	if !validPage(offset, limit, maxOffset) {
		return 0, 0, invalid
	}
	return offset, limit, nil
}

const storeMaxOffset = 100000

func storePage(query url.Values) (int, int, error) {
	return pageParams(query, 30, storeMaxOffset, store.ErrInvalid)
}

func validPage(offset, limit, maxOffset int) bool {
	return offset >= 0 && offset <= maxOffset && limit >= 1 && limit <= 100
}

// RespondList does not claim a total count. As in the legacy handler, a full page
// means has_more; nil items are serialized as an empty array, never null.
func RespondList[T any](w http.ResponseWriter, items []T, offset, limit int, err error) {
	if err != nil {
		Respond(w, nil, err)
		return
	}
	if !validPage(offset, limit, storeMaxOffset) {
		Respond(w, nil, store.ErrInvalid)
		return
	}
	if items == nil {
		items = []T{}
	}
	Respond(w, map[string]any{"items": items, "offset": offset, "limit": limit, "has_more": len(items) == limit}, nil)
}
