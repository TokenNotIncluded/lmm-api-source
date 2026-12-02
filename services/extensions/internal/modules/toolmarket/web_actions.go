// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package toolmarket

import (
	"context"
	"strings"
)

// webCall carries the authorized request context shared by the LegacyWeb
// action handlers, so the dispatcher stays a plain routing table.
type webCall struct {
	credential, account, permission string
	p                               Principal
	user                            int64
	in                              WebRequest
}

// reauthorizeWebCall repeats the exact-action check after a slow upstream operation.
func (m *Module) reauthorizeWebCall(ctx context.Context, c webCall) error {
	_, err := m.WebAuthorize(ctx, c.credential, c.account, c.permission)
	return err
}

func (m *Module) webActionConfigure(ctx context.Context, c webCall) (any, error) {
	value, err := payload[struct {
		Enabled     bool  `json:"enabled"`
		FeeBPS      int64 `json:"fee_bps"`
		RecipientID int64 `json:"recipient_id"`
	}](c.in.Body, "enabled", "fee_bps", "recipient_id")
	if err != nil {
		return nil, err
	}
	operation := c.in.OperationID
	if operation == "" {
		current, err := m.LegacyReadConfig(ctx)
		if err != nil {
			return nil, err
		}
		operation = digest([]any{"legacy-toolmarket-config-v2", c.p, current.Version, string(c.in.Body)})
	}
	return m.LegacySetConfig(ctx, c.credential, c.account, operation, LegacyMarketConfigUpdate{Enabled: value.Enabled, FeeBPS: value.FeeBPS, RecipientID: value.RecipientID})
}

func (m *Module) webActionSave(ctx context.Context, c webCall) (any, error) {
	v, err := payload[WebDraftInput](c.in.Body, "name", "execution_type", "visibility", "endpoint", "tools")
	if err != nil {
		return nil, err
	}
	if c.in.ID != "" {
		if err := m.invalidateAIReview(ctx, c.user, c.in.ID, "", false); err != nil {
			return nil, err
		}
	}
	return m.webSave(c.p, c.user, c.in.ID, v)
}

func (m *Module) webActionDetail(c webCall) (any, error) {
	var out WebDetail
	err := m.store.view(func(d database) error {
		w := webState(&d)
		s, ok := w.Services[c.in.ID]
		if !ok || s.Status == "deleted" {
			return ErrMissing
		}
		if c.in.Action == "draft" && s.OwnerID != c.user {
			return ErrMissing
		}
		v, e := webDraft(w, s)
		if e != nil {
			return e
		}
		out = webDetail(s, v, c.user, true)
		return nil
	})
	return out, err
}

func (m *Module) webActionMine(ctx context.Context, c webCall) (any, error) {
	in := c.in
	switch in.Kind {
	case "oauth-clients":
		return m.LegacyListMarketOAuthClients(ctx, c.credential, c.account, false, in.Offset, in.Limit)
	case "income":
		in.Action = "income"
		return m.legacyWebReports(ctx, c.credential, c.account, in)
	case "grants", "tokens", "budgets":
		return m.legacyWebMine(ctx, c.credential, c.account, c.user, in.Kind, in.Offset, in.Limit)
	}
	return m.webMine(c.user, in.Kind, in.Offset, in.Limit)
}

// webActionChecked runs an upstream-facing operation, then confirms the caller
// still holds the action permission before returning its result.
func (m *Module) webActionChecked(ctx context.Context, c webCall, run func() (any, error)) (any, error) {
	value, err := run()
	if err != nil {
		return nil, err
	}
	if err = m.reauthorizeWebCall(ctx, c); err != nil {
		return nil, err
	}
	return value, nil
}

func (m *Module) webActionSubmit(ctx context.Context, c webCall) (any, error) {
	in := c.in
	v, e := payload[struct {
		VersionID string `json:"version_id"`
	}](in.Body, "version_id")
	if e != nil || !validID.MatchString(v.VersionID) {
		return nil, ErrInvalid
	}
	_, creditQuotes := m.authority.(CoreLegacyQuotes)
	if in.Action == "activate" || creditQuotes {
		if e = m.webValidate(ctx, c.p, c.user, in.ID, v.VersionID, false, c.credential, c.account, c.permission); e != nil {
			return nil, e
		}
		if e = m.reauthorizeWebCall(ctx, c); e != nil {
			return nil, e
		}
	}
	if creditQuotes {
		if e = m.legacyRegisterVersionQuotes(ctx, c.credential, c.account, in.ID, v.VersionID); e != nil {
			return nil, e
		}
		if in.Action == "activate" {
			if e = m.legacyApproveVersionQuotes(ctx, c.credential, c.account, in.ID, v.VersionID, "private", true); e != nil {
				return nil, e
			}
		}
	}
	return nil, m.webTransitionReview(ctx, c.p, c.user, in.ID, v.VersionID, in.Action, c.credential)
}

func (m *Module) webActionReview(ctx context.Context, c webCall) (any, error) {
	in := c.in
	v, e := payload[struct {
		VersionID string `json:"version_id"`
		Approve   bool   `json:"approve"`
		Note      string `json:"note"`
	}](in.Body, "version_id", "approve", "note")
	if e != nil || !validID.MatchString(v.VersionID) || strings.TrimSpace(v.Note) == "" || len(v.Note) > 1000 {
		return nil, ErrInvalid
	}
	if err := m.invalidateAIReview(ctx, c.user, in.ID, v.VersionID, true); err != nil {
		return nil, err
	}
	if v.Approve {
		if e = m.webValidate(ctx, c.p, c.user, in.ID, v.VersionID, true, c.credential, c.account, c.permission); e != nil {
			return nil, e
		}
		if e = m.reauthorizeWebCall(ctx, c); e != nil {
			return nil, e
		}
	}
	if _, creditQuotes := m.authority.(CoreLegacyQuotes); creditQuotes {
		_, snapshot, err := m.legacyQuoteSnapshot(in.ID, v.VersionID)
		if err != nil {
			return nil, err
		}
		visibility := "public"
		if snapshot.Version.Visibility == "private" {
			visibility = "private"
		}
		if err = m.legacyApproveVersionQuotes(ctx, c.credential, c.account, in.ID, v.VersionID, visibility, v.Approve); err != nil {
			return nil, err
		}
	}
	return nil, m.webReview(c.p, c.user, in.ID, v.VersionID, v.Approve, v.Note)
}

func (m *Module) webActionFavorite(c webCall) (any, error) {
	v, e := payload[struct {
		Favorite bool `json:"favorite"`
	}](c.in.Body, "favorite")
	if e != nil {
		return nil, e
	}
	return nil, m.store.update(func(d *database) error {
		w := webState(d)
		key := digest([]any{c.user, c.in.ID})
		if v.Favorite {
			s, ok := w.Services[c.in.ID]
			version, found := w.Versions[s.LiveVersionID]
			if !ok || !found || !webVisible(s, version, c.user) || !m.builtinVersionAvailable(version) {
				return ErrMissing
			}
			if len(w.Favorites) >= 100000 {
				return ErrLimit
			}
			w.Favorites[key] = m.now().Unix()
		} else {
			delete(w.Favorites, key)
		}
		d.audit(c.p, "web.favorite", c.in.ID, "ok")
		return nil
	})
}

func (m *Module) webActionPause(ctx context.Context, c webCall) (any, error) {
	v, e := payload[struct {
		Paused bool `json:"paused"`
	}](c.in.Body, "paused")
	if e != nil {
		return nil, e
	}
	ack, e := m.legacyWebLifecycle(ctx, c.credential, c.account, c.p, c.user, c.in, v.Paused, false)
	if e != nil {
		return nil, e
	}
	return nil, m.store.update(func(d *database) error {
		w := webState(d)
		s, e := webOwned(w, c.user, c.in.ID)
		if e != nil {
			return e
		}
		if s.Status != "published" && s.Status != "paused" {
			return ErrConflict
		}
		if ack != nil {
			if err := legacyValidateLifecycleAck(s.CoreLifecycleRevision, s.Status, *ack); err != nil {
				return err
			}
			s.CoreLifecycleRevision = ack.Revision
		}
		if v.Paused {
			s.Status = "paused"
		} else {
			s.Status = "published"
		}
		s.UpdatedAt = m.now().Unix()
		w.Services[s.ID] = s
		d.audit(c.p, "web.pause", s.ID, "ok")
		return nil
	})
}

func (m *Module) webActionDelete(ctx context.Context, c webCall) (any, error) {
	if err := m.invalidateAIReview(ctx, c.user, c.in.ID, "", false); err != nil {
		return nil, err
	}
	ack, err := m.legacyWebLifecycle(ctx, c.credential, c.account, c.p, c.user, c.in, false, true)
	if err != nil {
		return nil, err
	}
	return nil, m.webDelete(c.p, c.user, c.in.ID, ack)
}
