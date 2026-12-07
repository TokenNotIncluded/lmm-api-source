// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package webcompat

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/composition"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules"
)

type devRelPublicFixture struct{ handler http.Handler }

func (devRelPublicFixture) Name() string            { return "devrel" }
func (m devRelPublicFixture) Handler() http.Handler { return m.handler }

func TestDevRelPublicRoutePreservesQueryAndPluginLifecycle(t *testing.T) {
	calls := 0
	reader := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		calls++
		if r.URL.Path != "/search" || r.URL.RawQuery != "q=rust&after=12&generation=fixture" {
			t.Errorf("reader path or query changed: %s", r.URL)
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"schema":1,"users":[]}`))
	})
	registered := []modules.Module{devRelPublicFixture{handler: reader}}
	host, err := modules.NewHost(registered, []byte(strings.Repeat("h", 40)))
	if err != nil {
		t.Fatal(err)
	}
	manager, err := modules.NewPluginManager(host, registered, "", composition.ModuleDescriptors()...)
	if err != nil {
		t.Fatal(err)
	}
	handler := Mount(host, nil, nil, nil, AdditionalServices{DevRel: reader, Plugins: manager})
	call := func() *httptest.ResponseRecorder {
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, httptest.NewRequest("GET", "/api/devrel/search?q=rust&after=12&generation=fixture", nil))
		return w
	}
	if got := call(); got.Code != 503 || calls != 0 {
		t.Fatalf("preparing host exposed dataset: %d", got.Code)
	}
	if err := host.MarkReady(); err != nil {
		t.Fatal(err)
	}
	if got := call(); got.Code != 200 || calls != 1 || !strings.Contains(got.Body.String(), `"schema":1`) {
		t.Fatalf("public reader unavailable: %d %s", got.Code, got.Body)
	}
	if _, err := manager.Disable("devrel"); err != nil {
		t.Fatal(err)
	}
	if got := call(); got.Code != 503 || calls != 1 {
		t.Fatalf("disabled reader still active: %d", got.Code)
	}
	if _, err := manager.Enable("devrel"); err != nil {
		t.Fatal(err)
	}
	if got := call(); got.Code != 200 || calls != 2 {
		t.Fatalf("re-enabled reader unavailable: %d %s", got.Code, got.Body)
	}
}
