// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"testing"
)

func TestCardKeyAdmissionProjectsOnlyPurchasableVariants(t *testing.T) {
	ctx := context.Background()
	f := ssmcpSetup(t)
	s := f.s.service
	const old = "other-variant"
	viewFor := func(view map[string]any, id string) map[string]any {
		t.Helper()
		for _, v := range view["variants"].([]map[string]any) {
			if v["id"] == id {
				return v
			}
		}
		t.Fatalf("missing variant %s", id)
		return nil
	}
	buyer := Account{Kind: "personal", ID: 2}
	must(t, s.LimitNewPurchasesToCardKeys(nil))
	view, err := s.PublicProduct(ctx, f.binding.ProductID)
	must(t, err)
	if view["trading_paused"] != true || len(view["payment_methods"].([]string)) != 0 {
		t.Fatal("the retired listing still advertises checkout")
	}
	if v := viewFor(view, old); v["enabled"] != false || v["sale_available"] != int64(0) {
		t.Fatal("retired variant still appears purchasable")
	}
	_, blocked, err := s.collectionProduct(ctx, buyer, collectionReference{ProductID: f.binding.ProductID, VariantID: old, Quantity: 1}, true)
	must(t, err)
	if blocked != "unavailable" {
		t.Fatal("saved retired cart should stay readable but not purchasable")
	}

	must(t, s.LimitNewPurchasesToCardKeys([]SSMCPStoreSKU{f.binding}))
	view, err = s.PublicProduct(ctx, f.binding.ProductID)
	must(t, err)
	if view["trading_paused"] != false || view["price_quota"] != int64(500000) ||
		viewFor(view, old)["enabled"] != false || viewFor(view, f.binding.VariantID)["enabled"] != true {
		t.Fatal("only the exact first-party binding should remain purchasable")
	}
	_, blocked, err = s.collectionProduct(ctx, buyer, collectionReference{ProductID: f.binding.ProductID, VariantID: f.binding.VariantID, Quantity: 1}, true)
	must(t, err)
	if blocked != "" {
		t.Fatal("trusted first-party cart stopped working")
	}

	row, err := s.LocateProduct(ctx, f.binding.ProductID)
	must(t, err)
	merchant, err := s.merchantProductView(row, 1)
	must(t, err)
	if viewFor(merchant, old)["enabled"] != true || len(merchant["payment_methods"].([]string)) != 1 {
		t.Fatal("merchant data was rewritten by the buyer projection")
	}

	must(t, s.WithStockKey(make([]byte, 32)))
	must(t, s.LimitNewPurchasesToCardKeys(nil))
	for i := range row.Variants {
		v := &row.Variants[i]
		if v.ID != old {
			v.Legacy.Template, v.TrackStock, v.Stock = "card-key", true, 3
		}
	}
	view, err = s.publicLegacyView(row, true)
	must(t, err)
	if view["trading_paused"] != false || view["unlimited_supply"] != false || view["sale_available"] != int64(3) ||
		viewFor(view, old)["enabled"] != false || viewFor(view, f.binding.VariantID)["enabled"] != true {
		t.Fatal("stocked card was hidden or its capacity inherited a retired unlimited SKU")
	}
	if f.funds.execCalls.Load() != 0 || f.funds.captureCalls.Load() != 0 {
		t.Fatal("displaying a listing or a saved cart moved funds")
	}
}
