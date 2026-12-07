// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package webcompat

import (
	"context"
	"errors"
	"net/http"
	"strings"

	"github.com/LIghtJUNction/gitstore"
	pb "github.com/TokenNotIncluded/lmm-api/extensions/internal/corepb"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

func NewGitStoreHandler(auth *Authenticator, service *gitstore.Service, origin string) (http.Handler, error) {
	if auth == nil || service == nil || origin == "" {
		return nil, gitstore.ErrUnavailable
	}
	handler := gitstore.NewHandler(service, func(ctx context.Context, request *http.Request) (gitstore.Actor, error) {
		self, err := auth.Verify(ctx, request)
		if err != nil {
			return gitstore.Actor{}, gitStoreAuthError(err)
		}
		return gitStoreActor(self, request.Header.Get("Authorization"))
	})
	return gitStoreOriginGuard(origin, handler), nil
}

func gitStoreAuthError(err error) error {
	switch {
	case errors.Is(err, store.ErrUnauthorized):
		return gitstore.ErrUnauthorized
	case errors.Is(err, store.ErrForbidden):
		return gitstore.ErrForbidden
	default:
		return gitstore.ErrUnavailable
	}
}

// Only the exact account and public recipient freshly authorized by Core
// become delivery authority. Request bodies and cookies cannot select them.
func gitStoreActor(self *pb.AuthorizeResponse, authorization string) (gitstore.Actor, error) {
	if self == nil || self.GetUserId() <= 0 {
		return gitstore.Actor{}, gitstore.ErrUnauthorized
	}
	recipient := self.GetAgePublicKey()
	if len(recipient) != 62 || !strings.HasPrefix(recipient, "age1") {
		return gitstore.Actor{}, gitstore.ErrUnavailable
	}
	return gitstore.Actor{ID: self.GetUserId(), Recipient: recipient, Credential: strings.TrimPrefix(authorization, "Bearer ")}, nil
}

// Browser writes use the configured origin. Native clients may omit Origin
// because they supply the explicit Bearer; cookies are never credentials here.
func gitStoreOriginGuard(origin string, next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet && r.Method != http.MethodHead && r.Method != http.MethodOptions {
			values := r.Header.Values("Origin")
			if len(values) > 1 || len(values) == 1 && values[0] != origin ||
				r.Header.Get("Sec-Fetch-Site") == "cross-site" {
				Respond(w, nil, store.ErrForbidden)
				return
			}
		}
		next.ServeHTTP(w, r)
	})
}

type gitStoreModule struct{ handler http.Handler }

func (*gitStoreModule) Name() string            { return "gitstore" }
func (m *gitStoreModule) Handler() http.Handler { return m.handler }
func NewGitStoreModule(handler http.Handler) modules.Module {
	return &gitStoreModule{handler: moduleUserCredential(handler)}
}
