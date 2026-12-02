// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package webcompat

import (
	"context"
	"net/http"
	"strings"
	"testing"

	pb "github.com/TokenNotIncluded/lmm-api/extensions/internal/corepb"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/ssmcprelay"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
)

func TestMountRelayRoutesFollowProviderPluginState(t *testing.T) {
	host, err := modules.NewHost(nil, []byte(hostToken))
	if err != nil {
		t.Fatal(err)
	}
	if err := host.MarkReady(); err != nil {
		t.Fatal(err)
	}
	core := &authCore{
		fn: func(context.Context, string) (*pb.AuthorizeResponse, error) {
			return nil, status.Error(codes.Unauthenticated, "revoked test session")
		},
	}
	manager := &pluginControllerFake{
		info: []modules.PluginInfo{
			{Name: "ssmcpd", Requires: []string{"store", "toolmarket"}},
		},
	}
	handler := Mount(host, newAuth(t, core), nil, nil, AdditionalServices{
		Plugins:    manager,
		SSMCPRelay: new(ssmcprelay.Service),
	})
	id := strings.Repeat("a", 64)
	requests := []struct {
		method string
		path   string
	}{
		{http.MethodGet, "/api/ssmcpd/orders/" + id},
		{http.MethodPost, "/api/ssmcpd/orders/" + id + "/confirm"},
		{http.MethodPost, "/api/ssmcpd/admin/orders/" + id + "/refund"},
	}
	for _, tc := range []struct {
		name     string
		enabled  bool
		wantAuth bool
	}{
		{name: "disabled provider with enabled dependencies"},
		{name: "enabled provider reaches authentication", enabled: true, wantAuth: true},
		{name: "disabling provider closes existing routes"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			manager.enabled = map[string]bool{"ssmcpd": tc.enabled, "store": true, "toolmarket": true}
			for _, request := range requests {
				before := core.calls
				response := pluginRequest(handler, request.method, request.path, "", webToken)
				wantStatus := http.StatusServiceUnavailable
				wantCode := "STORE_UNAVAILABLE"
				wantCalls := before
				if tc.wantAuth {
					wantStatus = http.StatusUnauthorized
					wantCode = "STORE_LOGIN_REQUIRED"
					wantCalls++
				}
				if response.Code != wantStatus || !strings.Contains(response.Body.String(), wantCode) || core.calls != wantCalls {
					t.Fatalf("%s %s: status=%d body=%s auth calls=%d want=%d",
						request.method, request.path, response.Code, response.Body, core.calls, wantCalls)
				}
			}
		})
	}
}
