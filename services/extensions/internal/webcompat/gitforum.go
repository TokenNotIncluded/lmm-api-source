// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package webcompat

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"strconv"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"

	"github.com/LIghtJUNction/gitforum"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

// NewGitForumHandler reuses live Core session verification. Public Git authors
// contain the verified account username and an opaque ID.
func NewGitForumHandler(auth *Authenticator, repository *gitforum.Repository, origin string) (http.Handler, error) {
	profileClient := &http.Client{
		Timeout: 4 * time.Second,
		CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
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
		name, err := gitForumUsername(ctx, profileClient, origin, request.Header.Get("Authorization"), self.GetUserId())
		if err != nil {
			return gitforum.Actor{}, err
		}
		return gitforum.Actor{
			ID: "lmm:" + strconv.FormatInt(self.GetUserId(), 10), Name: name,
			CanModerate: self.GetPlatformLevel() == 5 || self.GetPlatformLevel() == 6,
		}, nil
	}, origin)
}

// Read the profile through Core's same-origin endpoint using the session
// already verified by Core RPC. Only the username leaves this adapter.
func gitForumUsername(ctx context.Context, client *http.Client, origin, authorization string, userID int64) (string, error) {
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, origin+"/api/user/self", nil)
	if err != nil {
		return "", gitforum.ErrUnavailable
	}
	request.Header.Set("Authorization", authorization)
	response, err := client.Do(request)
	if err != nil {
		return "", gitforum.ErrUnavailable
	}
	defer response.Body.Close()
	switch response.StatusCode {
	case http.StatusUnauthorized:
		return "", gitforum.ErrUnauthorized
	case http.StatusForbidden:
		// Native personal sessions are not browser sessions. Keep their
		// existing pseudonymous display name.
		return "", nil
	case http.StatusOK:
	default:
		return "", gitforum.ErrUnavailable
	}
	var profile struct {
		Success bool `json:"success"`
		Data    struct {
			ID       int64  `json:"id"`
			Username string `json:"username"`
		} `json:"data"`
	}
	if err := json.NewDecoder(io.LimitReader(response.Body, 128<<10)).Decode(&profile); err != nil ||
		!profile.Success || profile.Data.ID != userID {
		return "", gitforum.ErrUnavailable
	}
	name := strings.TrimSpace(profile.Data.Username)
	if utf8.RuneCountInString(name) > 80 || strings.IndexFunc(name, unicode.IsControl) >= 0 {
		return "", gitforum.ErrUnavailable
	}
	return name, nil
}

type gitForumModule struct{ handler http.Handler }

func (*gitForumModule) Name() string            { return "gitforum" }
func (m *gitForumModule) Handler() http.Handler { return m.handler }

func NewGitForumModule(handler http.Handler) modules.Module {
	return &gitForumModule{handler: moduleUserCredential(handler)}
}
