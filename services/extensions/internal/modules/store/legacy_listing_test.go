// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"encoding/json"
	"testing"
)

func TestLegacyListingTransitionsAndSnapshot(t *testing.T) {
	ctx := context.Background()
	seller := Account{"personal", 1}
	repo := &stockCatalogueIndex{memoryRepo: newRepo(), shop: ID("legacy-web-shop-v1", seller)}
	s, err := New(repo, categoryAdmin{&authority{}}, nil)
	must(t, err)
	must(t, s.WithStockKey(make([]byte, 32)))
	input, err := json.Marshal(LegacyProductInput{Title: "Synthetic listing", PriceQuota: 500000, Template: "card-key", PaymentMethods: []string{"balance"}, PickupLoginRequired: true})
	must(t, err)
	saved, err := s.Legacy(ctx, sellerToken, seller, LegacyRequest{Action: "save_product", Body: input})
	must(t, err)
	id := saved.(map[string]any)["id"].(string)

	// Each operation reads back the committed row, including after a rejected transition.
	step := func(action, body string, want error, status string) {
		t.Helper()
		_, err := s.Legacy(ctx, sellerToken, seller, LegacyRequest{Action: action, ID: id, Body: json.RawMessage(body)})
		wantError(t, err, want)
		row, err := repo.FindProduct(ctx, id)
		must(t, err)
		p := row.Product
		var view struct {
			Status     string `json:"status"`
			ReviewedBy int64  `json:"reviewed_by"`
			ReviewNote string `json:"review_note"`
		}
		must(t, json.Unmarshal(p.LegacyPublic, &view))
		if p.Legacy.Status != status || view.Status != status || p.Published != (status == "published") {
			t.Fatalf("%s: stored=%s public=%s published=%v want %s", action, p.Legacy.Status, view.Status, p.Published, status)
		}
		if view.ReviewedBy != 0 || view.ReviewNote != "" {
			t.Fatalf("%s: private review in public snapshot", action)
		}
	}

	step("submit_product", "", ErrSellerTermsNotConfigured, "draft")
	step("save_terms", `{"content":"Synthetic terms","expected_version":""}`, nil, "draft")
	step("submit_product", `{"extra":true}`, ErrInvalid, "draft")
	step("submit_product", "{}", nil, "pending")
	step("review_product", `{"approve":false,"note":"Revise"}`, nil, "rejected")
	step("submit_product", "", nil, "pending")
	step("review_product", `{"approve":true,"note":"Checked"}`, nil, "published")
	step("paused", `{"paused":true}`, nil, "paused")
	step("listing", `{"listed":true}`, ErrConflict, "paused")
	step("paused", `{"paused":false}`, nil, "published")
	step("listing", `{"listed":false}`, nil, "unlisted")
	step("listing", `{"listed":true}`, nil, "published")
	step("unlist_product", "", nil, "unlisted")
	step("sale_limit", `{"available_count":2}`, ErrInvalid, "unlisted")
	step("delete_product", "", nil, "deleted")
	step("listing", `{"listed":true}`, ErrNotFound, "deleted")
}
