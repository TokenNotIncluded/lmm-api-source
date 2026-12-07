// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package webcompat

import (
	"context"
	"errors"
	"net/http"
	"strconv"

	"github.com/LIghtJUNction/gitforum"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

// NewGitForumHandler reuses live Core session verification. Public Git authors
// contain no Core user ID, email, session credential or browser-provided name.
func NewGitForumHandler(auth *Authenticator, repository *gitforum.Repository, origin string) (http.Handler, error) {
	return gitforum.NewHandler(repository, func(ctx context.Context, request *http.Request) (gitforum.Actor, error) {
		self, err := auth.Verify(ctx, request)
		switch {
		case errors.Is(err, store.ErrUnauthorized):
			return gitforum.Actor{}, gitforum.ErrUnauthorized
		case errors.Is(err, store.ErrForbidden):
			return gitforum.Actor{}, gitforum.ErrForbidden
		case err != nil:
			return gitforum.Actor{}, gitforum.ErrUnavailable
		}
		return gitforum.Actor{ID: "lmm:" + strconv.FormatInt(self.GetUserId(), 10)}, nil
	}, origin)
}

type gitForumModule struct{ handler http.Handler }

func (*gitForumModule) Name() string            { return "gitforum" }
func (m *gitForumModule) Handler() http.Handler { return m.handler }

func NewGitForumModule(handler http.Handler) modules.Module {
	return &gitForumModule{handler: moduleUserCredential(handler)}
}
