// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"bytes"
	"context"
	"encoding/json"
	"time"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/marketreview"
)

func (s *Service) changeLegacyListing(ctx context.Context, row LocatedProduct, r LegacyRequest, reviewer int64) error {
	var reviewRoute marketreview.Route
	if r.Action == "submit_product" {
		reviewRoute = s.review.Route(ctx)
	}
	return s.review.With(ctx, func(reviewModes marketreview.Modes) error {
		return s.repo.Within(ctx, row.ShopID, func(tx Tx) error {
			var p Product
			if err := tx.Get("products", r.ID, &p); err != nil {
				return err
			}
			m := p.Legacy
			if m == nil {
				return ErrUnavailable
			}
			if m.Status == "deleted" {
				if r.Action == "delete_product" {
					return nil
				}
				return ErrNotFound
			}

			var err error
			switch r.Action {
			case "submit_product":
				err = p.submitLegacyProduct(tx, row.Owner.ID, reviewModes.Store, reviewRoute)
			case "review_product":
				err = p.reviewLegacyProduct(tx, reviewer, r.Body)
			case "unlist_product":
				p.AIReview.Invalidate("stale", time.Now().Unix())
				p.setLegacyStatus("unlisted")
			case "delete_product":
				// Retire the listing and its review together, retaining order and inventory history.
				p.AIReview.Invalidate("stale", time.Now().Unix())
				p.setLegacyStatus("deleted")
			case "paused":
				err = p.pauseLegacyProduct(r.Body)
			case "listing":
				err = p.setLegacyListing(tx, r.Body)
			case "sale_limit", "sales_availability":
				err = p.setLegacySaleLimit(tx, r)
			default:
				return ErrUnavailable
			}
			if err != nil {
				return err
			}
			m.UpdatedAt = time.Now().Unix()
			return putLegacyProduct(tx, &p, row.Owner)
		})
	})
}

func (p *Product) setLegacyStatus(status string) {
	p.Legacy.Status = status
	p.Published = status == "published"
}

func requireLegacySellerTerms(tx Tx) error {
	terms, err := readLegacyTerms(tx)
	if err != nil {
		return err
	}
	if terms == nil {
		return ErrSellerTermsNotConfigured
	}
	return nil
}

func (p *Product) submitLegacyProduct(tx Tx, ownerID int64, mode marketreview.Mode, route marketreview.Route) error {
	m := p.Legacy
	if err := checkSubmittedPrices(tx, *p); err != nil {
		return err
	}
	if err := requireLegacySellerTerms(tx); err != nil {
		return err
	}
	if effectiveVisibility(m.Visibility, m.TestMode) == "private" {
		return ErrInvalid
	}
	if m.Status != "draft" && m.Status != "rejected" {
		return ErrConflict
	}
	p.setLegacyStatus("pending")
	parts := []string{p.Title, m.Description}
	for _, link := range m.Links {
		parts = append(parts, link.Title)
	}
	text, textErr := marketreview.PublicText(parts...)
	version := ID(p.Title, m.Description, m.Links, m.UpdatedAt, p.AIReview.Sequence+1)
	return p.AIReview.Enqueue("product", p.ID, version, ownerID, mode, route, text, textErr, time.Now().Unix())
}

func (p *Product) reviewLegacyProduct(tx Tx, reviewer int64, body json.RawMessage) error {
	m := p.Legacy
	var in struct {
		Approve bool   `json:"approve"`
		Note    string `json:"note"`
	}
	if err := legacyDecode(body, &in); err != nil {
		return err
	}
	if len(in.Note) > 4000 {
		return ErrInvalid
	}
	if m.Status != "pending" && !p.AIReview.Automatic() {
		return ErrConflict
	}
	if in.Approve {
		if err := requireLegacySellerTerms(tx); err != nil {
			return err
		}
	}
	p.recordLegacyReview(in.Approve, reviewer, in.Note, time.Now().Unix())
	p.AIReview.Invalidate("overridden", time.Now().Unix())
	return nil
}

func (p *Product) recordLegacyReview(approve bool, reviewer int64, note string, now int64) {
	if approve {
		p.setLegacyStatus("published")
	} else {
		p.setLegacyStatus("rejected")
	}
	m := p.Legacy
	m.Approved = approve
	m.ReviewedBy = reviewer
	m.ReviewedAt = now
	m.ReviewNote = note
}

func (p *Product) pauseLegacyProduct(body json.RawMessage) error {
	m := p.Legacy
	var in struct {
		Paused *bool `json:"paused"`
	}
	if legacyDecode(body, &in) != nil || in.Paused == nil {
		return ErrInvalid
	}
	if !m.Approved || (m.Status != "published" && m.Status != "paused") {
		return ErrConflict
	}
	if *in.Paused {
		p.setLegacyStatus("paused")
	} else {
		p.setLegacyStatus("published")
	}
	return nil
}

func (p *Product) setLegacyListing(tx Tx, body json.RawMessage) error {
	m := p.Legacy
	var in struct {
		Listed *bool `json:"listed"`
	}
	if legacyDecode(body, &in) != nil || in.Listed == nil {
		return ErrInvalid
	}
	if !*in.Listed {
		p.setLegacyStatus("unlisted")
		return nil
	}
	if m.Status != "unlisted" || m.ReviewedAt == 0 || !m.Approved {
		return ErrConflict
	}
	if err := requireLegacySellerTerms(tx); err != nil {
		return err
	}
	p.setLegacyStatus("published")
	return nil
}

func (p *Product) setLegacySaleLimit(tx Tx, r LegacyRequest) error {
	m := p.Legacy
	var field struct {
		Limit     json.RawMessage `json:"sale_limit"`
		Available json.RawMessage `json:"available_count"`
	}
	if legacyDecode(r.Body, &field) != nil {
		return ErrInvalid
	}
	raw, extra := field.Limit, field.Available
	if r.Action == "sales_availability" {
		raw, extra = field.Available, field.Limit
	}
	if len(raw) == 0 || len(extra) != 0 {
		return ErrInvalid
	}
	if bytes.Equal(raw, []byte("null")) {
		m.SaleLimit = nil
		return nil
	}
	var limit int64
	if json.Unmarshal(raw, &limit) != nil || limit < 0 {
		return ErrInvalid
	}
	if r.Action == "sales_availability" {
		stats, ok := tx.(interface{ paidProductQuantity(string) (int64, error) })
		if !ok {
			return ErrUnavailable
		}
		paid, err := stats.paidProductQuantity(p.ID)
		if err != nil {
			return err
		}
		if paid < 0 || limit > legacySafeInteger-paid {
			return ErrInvalid
		}
		limit += paid
	}
	m.SaleLimit = &limit
	return nil
}
