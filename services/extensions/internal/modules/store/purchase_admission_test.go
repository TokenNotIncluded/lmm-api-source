// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"testing"
)

func TestCardKeyAdmissionPreservesHistoricalOrdersAndExactRelaySKU(t *testing.T) {
	ctx := context.Background()
	f := ssmcpSetup(t)
	s := f.s.service
	buyer := Account{Kind: "personal", ID: 2}
	purchase := f.checkout
	purchase.VariantID = "other-variant"
	checkout := func(in legacyCheckout) (any, error) {
		return s.Legacy(ctx, buyerToken, buyer, LegacyRequest{Action: "create_order", Body: ssmcpJSON(t, in)})
	}

	value, err := checkout(purchase)
	must(t, err)
	id := value.(map[string]any)["order"].(map[string]any)["id"].(string)
	must(t, s.LimitNewPurchasesToCardKeys([]SSMCPStoreSKU{f.binding}))
	value, err = checkout(purchase)
	must(t, err)
	if value.(map[string]any)["created"] != false ||
		value.(map[string]any)["order"].(map[string]any)["id"] != id {
		t.Fatal("historical fixed-content checkout did not replay the original order")
	}
	_, err = s.Legacy(ctx, buyerToken, buyer, LegacyRequest{Action: "by_request_key", ID: purchase.RequestKey})
	must(t, err)
	_, err = s.Legacy(ctx, otherToken, Account{Kind: "personal", ID: 3}, LegacyRequest{Action: "by_request_key", ID: purchase.RequestKey})
	wantError(t, err, ErrNotFound)

	changed := purchase
	changed.Quantity++
	_, err = checkout(changed)
	wantError(t, err, ErrConflict)

	purchase.RequestKey = "fresh-fixed-content"
	_, err = checkout(purchase)
	wantError(t, err, ErrForbidden)
	_, err = s.LocateOrder(ctx, ID("order", buyer, buyer.ID, purchase.RequestKey))
	wantError(t, err, ErrNotFound)
	if f.funds.execCalls.Load() != 0 || f.funds.captureCalls.Load() != 0 {
		t.Fatal("admission, denial, lookup, or replay moved funds")
	}

	// Exact first-party binding retains new sales; another variant of the same
	// product was refused above. Wallet's virtual top-up is not routed here.
	purchase.RequestKey = "fresh-official-relay"
	purchase.VariantID = f.binding.VariantID
	_, err = checkout(purchase)
	must(t, err)

	// The original awaiting-payment order retains its paid delivery route.
	_, err = s.Legacy(ctx, buyerToken, buyer, LegacyRequest{Action: "pay_order", ID: id, Body: ssmcpJSON(t, map[string]any{})})
	must(t, err)
	_, err = s.Legacy(ctx, buyerToken, buyer, LegacyRequest{Action: "pay_order", ID: id, Body: ssmcpJSON(t, map[string]any{})})
	must(t, err)
	if f.funds.execCalls.Load() != 1 || f.funds.captureCalls.Load() != 1 {
		t.Fatal("historical order did not settle exactly once")
	}
}

func TestCardKeyAdmissionReservesCardButNotOtherStockTemplates(t *testing.T) {
	ctx := context.Background()
	f := ssmcpSetup(t)
	s := f.s.service
	must(t, s.WithStockKey(make([]byte, 32)))
	must(t, s.LimitNewPurchasesToCardKeys(nil))
	buyer := Account{Kind: "personal", ID: 2}
	purchase := f.checkout
	setTemplate := func(template string) {
		t.Helper()
		must(t, f.repo.Within(ctx, f.binding.ShopID, func(tx Tx) error {
			var variant Variant
			if err := tx.Get("variants", f.binding.VariantID, &variant); err != nil {
				return err
			}
			variant.Legacy.Template, variant.Legacy.FixedContent = template, ""
			variant.TrackStock, variant.Stock = true, 1
			if err := tx.Put("variants", variant.ID, variant); err != nil {
				return err
			}
			return tx.Put("stock_items", "synthetic-stock", StockItem{
				ID: "synthetic-stock", ProductID: variant.ProductID, VariantID: variant.ID, State: stockAvailable,
			})
		}))
	}
	for _, template := range []string{"text", "redemption-code", "license-key", "download-link", "account-details"} {
		setTemplate(template)
		_, err := s.Legacy(ctx, buyerToken, buyer, LegacyRequest{Action: "create_order", Body: ssmcpJSON(t, purchase)})
		wantError(t, err, ErrForbidden)
	}
	setTemplate("card-key")
	value, err := s.Legacy(ctx, buyerToken, buyer, LegacyRequest{Action: "create_order", Body: ssmcpJSON(t, purchase)})
	must(t, err)
	if value.(map[string]any)["created"] != true {
		t.Fatal("new card order did not reserve")
	}
	if f.funds.execCalls.Load() != 0 || f.funds.captureCalls.Load() != 0 {
		t.Fatal("new awaiting-payment reservation moved funds")
	}
	must(t, f.repo.Within(ctx, f.binding.ShopID, func(tx Tx) error {
		var item StockItem
		if err := tx.Get("stock_items", "synthetic-stock", &item); err != nil {
			return err
		}
		if item.State != stockReserved || item.OrderID == "" {
			t.Fatal("new card order did not reserve exact stock")
		}
		return nil
	}))
}
