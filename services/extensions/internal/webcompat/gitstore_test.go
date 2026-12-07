// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package webcompat

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/LIghtJUNction/gitstore"
	pb "github.com/TokenNotIncluded/lmm-api/extensions/internal/corepb"
)

func TestGitStoreActorUsesCoreRecipientAndNeverSerializesSession(t *testing.T) {
	const recipient = "age1zvkyg2lqzraa2lnjvqej32nkuu0ues2s82hzrye869xeexvn73equnujwj"
	self := &pb.AuthorizeResponse{UserId: 17, AgePublicKey: recipient}
	actor, err := gitStoreActor(self, "Bearer synthetic-current-session")
	if err != nil || actor.ID != 17 || actor.Recipient != recipient || actor.Credential != "synthetic-current-session" {
		t.Fatal("Core-authorized identity was not preserved")
	}
	raw, err := json.Marshal(actor)
	if err != nil || string(raw) != "{}" {
		t.Fatal("internal actor material is serializable")
	}
	for _, self := range []*pb.AuthorizeResponse{nil, {UserId: 0, AgePublicKey: recipient}, {UserId: 17}, {UserId: 17, AgePublicKey: "client-selected-key"}} {
		actor, err := gitStoreActor(self, "Bearer synthetic-current-session")
		if err == nil || actor != (gitstore.Actor{}) {
			t.Fatal("missing current Core recipient accepted")
		}
	}
}

func TestGitStoreBrowserWritesRejectConflictingOriginsBeforeAuthorization(t *testing.T) {
	calls := 0
	handler := gitStoreOriginGuard("https://shop.example", http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		calls++
		w.WriteHeader(http.StatusNoContent)
	}))
	for _, tc := range []struct {
		origins []string
		site    string
		want    int
	}{
		{[]string{"https://shop.example"}, "same-origin", 204},
		{nil, "", 204},
		{[]string{"https://evil.example"}, "cross-site", 403},
		{[]string{"https://shop.example", "https://evil.example"}, "", 403},
		{[]string{"null"}, "", 403},
	} {
		request := httptest.NewRequest("POST", "/api/gitstore/orders", nil)
		for _, origin := range tc.origins {
			request.Header.Add("Origin", origin)
		}
		request.Header.Set("Sec-Fetch-Site", tc.site)
		response := httptest.NewRecorder()
		handler.ServeHTTP(response, request)
		if response.Code != tc.want {
			t.Fatalf("origin admission: got %d want %d", response.Code, tc.want)
		}
	}
	if calls != 2 {
		t.Fatalf("blocked writes reached the authorized handler: %d", calls)
	}
}
