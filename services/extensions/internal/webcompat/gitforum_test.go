// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package webcompat

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"testing"

	"github.com/LIghtJUNction/gitforum"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/composition"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/coreclient"
	pb "github.com/TokenNotIncluded/lmm-api/extensions/internal/corepb"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules"
	"google.golang.org/grpc"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/credentials/insecure"
	"google.golang.org/grpc/metadata"
	"google.golang.org/grpc/status"
	"google.golang.org/grpc/test/bufconn"
)

var gitForumTestHost = "lmms_" + strings.Repeat("h", 43)
var gitForumTestSession = "lmms_" + strings.Repeat("u", 43)
var gitForumTestRPC = "synthetic-gitforum-core-service-token-0001"

type gitForumCore struct {
	pb.UnimplementedCoreControlServer
	t     *testing.T
	mu    sync.Mutex
	calls int
	mode  string
}

func (c *gitForumCore) Authorize(ctx context.Context, _ *pb.AuthorizeRequest) (*pb.AuthorizeResponse, error) {
	c.mu.Lock()
	c.calls++
	mode := c.mode
	c.mu.Unlock()
	md, _ := metadata.FromIncomingContext(ctx)
	if values := md.Get("authorization"); len(values) != 1 || values[0] != "Bearer "+gitForumTestRPC {
		c.t.Errorf("wrong Core service credential: %v", values)
	}
	if values := md.Get("x-lmm-user-credential"); len(values) != 1 || values[0] != gitForumTestSession {
		c.t.Errorf("wrong live Core session: %v", values)
	}
	if values := md.Get("x-lmm-protocol"); len(values) != 1 || values[0] != "1" {
		c.t.Errorf("wrong Core protocol: %v", values)
	}
	self := &pb.AuthorizeResponse{UserId: 17, CredentialKind: pb.CredentialKind_CREDENTIAL_KIND_SESSION, Owner: &pb.Account{Kind: pb.AccountKind_ACCOUNT_KIND_PERSONAL, Id: 17}}
	switch mode {
	case "admin":
		self.PlatformLevel = 5
	case "owner":
		self.PlatformLevel = 6
	case "member":
		self.PlatformLevel = 4
	case "revoked":
		return nil, status.Error(codes.Unauthenticated, "private-Core-error-must-not-leak")
	case "unavailable":
		return nil, status.Error(codes.Unavailable, "private-Core-error-must-not-leak")
	case "api-key":
		self.CredentialKind = pb.CredentialKind_CREDENTIAL_KIND_API_KEY
	case "team":
		self.Owner.Kind = pb.AccountKind_ACCOUNT_KIND_TEAM
	}
	return self, nil
}
func (c *gitForumCore) set(mode string) { c.mu.Lock(); defer c.mu.Unlock(); c.mode = mode }
func (c *gitForumCore) count() int      { c.mu.Lock(); defer c.mu.Unlock(); return c.calls }

// Restricted cloud runners may forbid AF_UNIX. Their adapter tests still use
// real gRPC messages through bufconn; normal CI exercises coreclient over Unix.
type gitForumBufferedCore struct{ rpc pb.CoreControlClient }

func (c gitForumBufferedCore) Authorize(ctx context.Context, token string) (*pb.AuthorizeResponse, error) {
	ctx, cancel := context.WithTimeout(ctx, coreclient.Timeout)
	defer cancel()
	ctx = metadata.NewOutgoingContext(ctx, metadata.Pairs(
		"authorization", "Bearer "+gitForumTestRPC,
		"x-lmm-user-credential", token, "x-lmm-protocol", "1"))
	return c.rpc.Authorize(ctx, &pb.AuthorizeRequest{})
}

func gitForumIntegration(t *testing.T) (http.Handler, *modules.Host, *modules.PluginManager, *gitForumCore, *gitforum.Repository) {
	t.Helper()
	dir, err := os.MkdirTemp("", "gf-core-")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.RemoveAll(dir) })
	socket := filepath.Join(dir, "core.sock")
	listener, err := net.Listen("unix", socket)
	var buffered *bufconn.Listener
	if err != nil {
		if !errors.Is(err, syscall.EPERM) && !errors.Is(err, syscall.EACCES) {
			t.Fatal(err)
		}
		t.Log("Unix sockets are denied in this runner; using the in-memory gRPC transport")
		buffered = bufconn.Listen(1 << 20)
		listener = buffered
	}
	core := &gitForumCore{t: t}
	server := grpc.NewServer()
	pb.RegisterCoreControlServer(server, core)
	go func() { _ = server.Serve(listener) }()
	t.Cleanup(server.Stop)
	var corePort Core
	if buffered == nil {
		client, err := coreclient.New(socket, []byte(gitForumTestRPC))
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { _ = client.Close() })
		corePort = client
	} else {
		client, err := grpc.NewClient("passthrough:///gitforum-test-core",
			grpc.WithTransportCredentials(insecure.NewCredentials()),
			grpc.WithContextDialer(func(ctx context.Context, _ string) (net.Conn, error) {
				return buffered.DialContext(ctx)
			}), grpc.WithDisableRetry())
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { _ = client.Close() })
		corePort = gitForumBufferedCore{rpc: pb.NewCoreControlClient(client)}
	}
	auth, err := NewAuthenticator(corePort, []byte(gitForumTestHost))
	if err != nil {
		t.Fatal(err)
	}
	github := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		t.Errorf("context/auth/lifecycle request unexpectedly reached GitHub: %s", r.URL)
		w.WriteHeader(500)
	}))
	t.Cleanup(github.Close)
	repository, err := gitforum.New(gitforum.Config{Owner: "example", Repository: "forum", Branch: "main", SiteURL: "https://example.github.io/forum/", Token: strings.Repeat("g", 40), AuthorKey: bytes.Repeat([]byte("k"), 32), APIBaseURL: github.URL})
	if err != nil {
		t.Fatal(err)
	}
	profile := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet || r.URL.Path != "/api/user/self" || r.Header.Get("Authorization") != "Bearer "+gitForumTestSession {
			t.Error("unexpected Core profile request")
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		_, _ = w.Write([]byte(`{"success":true,"data":{"id":17,"username":"forum-user","display_name":"Display Name","email":"private@example.test"}}`))
	}))
	t.Cleanup(profile.Close)
	forum, err := NewGitForumHandler(auth, repository, profile.URL)
	if err != nil {
		t.Fatal(err)
	}
	registered := []modules.Module{NewGitForumModule(forum)}
	host, err := modules.NewHost(registered, []byte(gitForumTestHost))
	if err != nil {
		t.Fatal(err)
	}
	manager, err := modules.NewPluginManager(host, registered, "", composition.ModuleDescriptors()...)
	if err != nil {
		t.Fatal(err)
	}
	return Mount(host, auth, nil, nil, AdditionalServices{GitForum: forum, Plugins: manager}), host, manager, core, repository
}

func gitForumCall(handler http.Handler, path, authorization, userCredential string) *httptest.ResponseRecorder {
	r := httptest.NewRequest("GET", path, nil)
	if authorization != "" {
		r.Header.Set("Authorization", "Bearer "+authorization)
	}
	if userCredential != "" {
		r.Header.Set("X-LMM-User-Credential", userCredential)
	}
	r.Header.Set("X-LMM-User-ID", "999")
	r.Header.Set("X-LMM-Account-ID", "999")
	r.Header.Set("Cookie", "session="+gitForumTestHost)
	w := httptest.NewRecorder()
	handler.ServeHTTP(w, r)
	return w
}

func TestGitForumLiveCoreSessionAndHostCredentialSeparation(t *testing.T) {
	h, host, _, core, repository := gitForumIntegration(t)
	if err := host.MarkReady(); err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct{ path, authorization, user string }{
		{"/api/gitforum/context", "", gitForumTestSession},
		{"/api/gitforum/context", gitForumTestHost, gitForumTestSession},
		{"/extensions/v1/gitforum/context", gitForumTestSession, gitForumTestSession},
		{"/extensions/v1/gitforum/context", gitForumTestHost, ""},
		{"/extensions/v1/gitforum/context", gitForumTestHost, gitForumTestHost},
	} {
		got := gitForumCall(h, tc.path, tc.authorization, tc.user)
		if got.Code != 401 || core.count() != 0 {
			t.Fatalf("host/header identity became user authority: %s status=%d calls=%d", tc.path, got.Code, core.count())
		}
	}
	expected, err := repository.PublicAuthor(gitforum.Actor{ID: "lmm:17", Name: "forum-user"})
	if err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct{ path, authorization, user string }{
		{"/api/gitforum/context?user_id=999&account_id=999", gitForumTestSession, gitForumTestHost},
		{"/extensions/v1/gitforum/context", gitForumTestHost, gitForumTestSession},
	} {
		got := gitForumCall(h, tc.path, tc.authorization, tc.user)
		var payload struct {
			Success bool
			Data    gitforum.Context
		}
		if got.Code != 200 || json.Unmarshal(got.Body.Bytes(), &payload) != nil || !payload.Success || payload.Data.Author != expected {
			t.Fatalf("live Core author not used: status=%d body=%s", got.Code, got.Body)
		}
		if got.Header().Get("Cache-Control") != "no-store" {
			t.Fatal("authenticated context is cacheable")
		}
		for _, secret := range []string{gitForumTestSession, gitForumTestHost, gitForumTestRPC, "lmm:17", "private@example.test", "Display Name"} {
			if strings.Contains(got.Body.String(), secret) {
				t.Fatal("public author exposed internal identity or credential")
			}
		}
	}
	if core.count() != 2 {
		t.Fatalf("expected one live authorization per accepted request, got %d", core.count())
	}
	for _, tc := range []struct {
		mode   string
		status int
	}{{"revoked", 401}, {"api-key", 403}, {"team", 403}, {"unavailable", 502}} {
		core.set(tc.mode)
		before := core.count()
		got := gitForumCall(h, "/api/gitforum/context", gitForumTestSession, "")
		if got.Code != tc.status || core.count() != before+1 || strings.Contains(got.Body.String(), "private-Core-error") {
			t.Fatalf("live claim/availability change ignored: %s status=%d body=%s", tc.mode, got.Code, got.Body)
		}
	}
}

func TestGitForumRealPluginLifecycleGatesBothEntrypoints(t *testing.T) {
	h, host, manager, core, _ := gitForumIntegration(t)
	callWeb := func() *httptest.ResponseRecorder {
		return gitForumCall(h, "/api/gitforum/context", gitForumTestSession, "")
	}
	callModule := func() *httptest.ResponseRecorder {
		return gitForumCall(h, "/extensions/v1/gitforum/context", gitForumTestHost, gitForumTestSession)
	}
	if got := callWeb(); got.Code != 503 || core.count() != 0 {
		t.Fatalf("preparing host accepted forum: %d", got.Code)
	}
	if err := host.MarkReady(); err != nil {
		t.Fatal(err)
	}
	if got := callWeb(); got.Code != 200 {
		t.Fatalf("registered forum unavailable: %d %s", got.Code, got.Body)
	}
	if got := callModule(); got.Code != 200 {
		t.Fatalf("registered module unavailable: %d %s", got.Code, got.Body)
	}
	if _, err := manager.Disable("gitforum"); err != nil {
		t.Fatal(err)
	}
	before := core.count()
	if got := callWeb(); got.Code != 503 {
		t.Fatalf("disabled Web forum accepted: %d", got.Code)
	}
	if got := callModule(); got.Code != 404 {
		t.Fatalf("disabled module remained routed: %d", got.Code)
	}
	if core.count() != before {
		t.Fatal("disabled plugin contacted Core")
	}
	if _, err := manager.Enable("gitforum"); err != nil {
		t.Fatal(err)
	}
	if got := callWeb(); got.Code != 200 {
		t.Fatalf("re-enabled Web forum unavailable: %d %s", got.Code, got.Body)
	}
	if got := callModule(); got.Code != 200 {
		t.Fatalf("re-enabled module unavailable: %d %s", got.Code, got.Body)
	}
	host.BeginDrain()
	before = core.count()
	if got := callWeb(); got.Code != 503 || got.Header().Get("Retry-After") != "1" {
		t.Fatalf("draining Web forum accepted: %d", got.Code)
	}
	if got := callModule(); got.Code != 503 {
		t.Fatalf("draining module accepted: %d", got.Code)
	}
	if core.count() != before {
		t.Fatal("draining plugin contacted Core")
	}
}

func TestGitForumUsernameRejectsProfileForAnotherAccount(t *testing.T) {
	profile := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{"success":true,"data":{"id":99,"username":"someone-else"}}`))
	}))
	defer profile.Close()
	name, err := gitForumUsername(context.Background(), profile.Client(), profile.URL, "Bearer "+gitForumTestSession, 17)
	if name != "" || !errors.Is(err, gitforum.ErrUnavailable) {
		t.Fatalf("mismatched profile returned %q, %v", name, err)
	}
}

func TestGitForumModerationFollowsLiveCoreLevel(t *testing.T) {
	h, host, _, core, _ := gitForumIntegration(t)
	if err := host.MarkReady(); err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct {
		mode    string
		allowed bool
	}{{"member", false}, {"admin", true}, {"owner", true}, {"member", false}} {
		core.set(tc.mode)
		got := gitForumCall(h, "/api/gitforum/context?can_moderate=true", gitForumTestSession, "")
		var response struct {
			Data struct {
				CanModerate *bool `json:"can_moderate"`
			}
		}
		if got.Code != http.StatusOK || json.Unmarshal(got.Body.Bytes(), &response) != nil ||
			response.Data.CanModerate == nil || *response.Data.CanModerate != tc.allowed {
			t.Fatalf("%s: %d %s", tc.mode, got.Code, got.Body)
		}
	}
}
