// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package webcompat

import (
	"net/http"
	"testing"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/operations"
)

func TestRetiredIoNetHTTPRoutesAreAbsent(t *testing.T) {
	core := &authCore{}
	mux := http.NewServeMux()
	RegisterOperations(mux, newAuth(t, core), &operations.Service{})
	for _, tc := range []struct{ method, path string }{
		{http.MethodGet, "/api/deployments/settings"},
		{http.MethodGet, "/api/deployments/operations"},
		{http.MethodPut, "/api/deployments/settings"},
		{http.MethodPost, "/api/deployments/"},
		{http.MethodPost, "/api/deployments/original/extend"},
	} {
		w := operationsRequest(mux, tc.method, tc.path, `{}`, webToken)
		if w.Code != http.StatusNotFound || core.calls != 0 {
			t.Fatalf("retired deployment route %s %s: status=%d auth=%d", tc.method, tc.path, w.Code, core.calls)
		}
	}
}
