// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package pgtest

import (
	"context"
	"testing"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

// Exercise the production SQL adapter with the existing disposable database
// schema. Only synthetic persisted orders are used; no money port is installed.
func TestPostgresSSMCPStoreOrderScopeAndPagination(t *testing.T) {
	db := legacyDatabase(t)
	repo, err := store.NewPostgres(db)
	must(t, err)
	service, err := store.New(repo, legacyAuthority{}, nil)
	must(t, err)
	ctx := context.Background()
	seller := store.Account{Kind: "personal", ID: 1}
	buyer := store.Account{Kind: "personal", ID: 2}
	other := store.Account{Kind: "personal", ID: 3}
	shop := store.ID("ssmcp-order-page-shop", 1)
	otherShop := store.ID("ssmcp-order-page-shop", 2)
	sellingShop := store.ID("ssmcp-order-page-shop", 3)
	price := store.Price{Unit: "credits", Amount: 10000}
	bindings := []store.SSMCPStoreSKU{
		{ProductID: "relay-product", ShopID: shop, VariantID: "relay-v", SellerKind: "personal", SellerID: 1},
		{ProductID: "relay-product", ShopID: shop, VariantID: "retired-v", SellerKind: "personal", SellerID: 1},
		{ProductID: "sold-product", ShopID: sellingShop, VariantID: "sold-v", SellerKind: "personal", SellerID: 2},
	}
	scoped, err := store.NewSSMCPStore(service, bindings)
	must(t, err)
	order := func(id string, purchaser, owner store.Account, variant, frozenProduct string) store.Order {
		o := store.Order{ID: id, Buyer: purchaser, Seller: owner, VariantID: variant,
			ProductTitle: "Synthetic relay", Title: "Synthetic relay", Quantity: 1,
			UnitPrice: price, Total: price, State: store.Paid}
		if frozenProduct != "" {
			o.Legacy = &store.LegacyOrderMetadata{ProductID: frozenProduct, CreatedAt: 123,
				PaymentMethod: "balance", DeliveryTemplate: "fixed-content"}
		}
		return o
	}
	seed := func(shopID string, owner store.Account, variants []store.Variant, orders []store.Order) {
		t.Helper()
		must(t, repo.Within(ctx, shopID, func(tx store.Tx) error {
			if err := tx.Put("shops", shopID, store.Shop{ID: shopID, Owner: owner, Title: "Synthetic relay shop"}); err != nil {
				return err
			}
			for _, v := range variants {
				if err := tx.Put("variants", v.ID, v); err != nil {
					return err
				}
			}
			for _, o := range orders {
				if err := tx.Put("orders", o.ID, o); err != nil {
					return err
				}
			}
			return nil
		}))
	}
	seed(shop, seller, []store.Variant{
		{ID: "relay-v", ProductID: "relay-product", Price: price, Quota: -1},
		{ID: "other-v", ProductID: "other-product", Price: price, Quota: -1},
	}, []store.Order{
		order("a-own-native", buyer, seller, "relay-v", ""),
		order("b-other-buyer", other, seller, "relay-v", ""),
		// The original product remains readable after the live variant disappears.
		order("c-own-frozen", buyer, seller, "retired-v", "relay-product"),
		order("d-other-sku", buyer, seller, "other-v", ""),
		order("e-wrong-seller-id", buyer, other, "relay-v", ""),
		order("f-wrong-seller-kind", buyer, store.Account{Kind: "team", ID: 1}, "relay-v", ""),
		order("g-wrong-buyer-kind", store.Account{Kind: "team", ID: 2}, seller, "relay-v", ""),
		order("j-own-second", buyer, seller, "relay-v", ""),
	})
	seed(otherShop, seller, nil, []store.Order{
		order("h-other-shop", buyer, seller, "relay-v", ""),
	})
	seed(sellingShop, buyer, []store.Variant{
		{ID: "sold-v", ProductID: "sold-product", Price: price, Quota: -1},
	}, []store.Order{
		order("i-only-selling", other, buyer, "sold-v", ""),
	})
	products := map[string]string{
		"a-own-native": "relay-product", "b-other-buyer": "relay-product",
		"c-own-frozen": "relay-product", "i-only-selling": "sold-product",
		"j-own-second": "relay-product",
	}
	for _, tc := range []struct {
		name, token string
		actor       store.Account
		ids         []string
	}{
		{"buyer", "buyer", buyer, []string{"a-own-native", "c-own-frozen", "j-own-second"}},
		{"other_buyer", "outsider", other, []string{"b-other-buyer", "i-only-selling"}},
		{"seller_has_no_purchases", "seller", seller, nil},
		{"empty_buyer", "admin", store.Account{Kind: "personal", ID: 4}, nil},
	} {
		t.Run(tc.name, func(t *testing.T) {
			for offset := 0; offset <= len(tc.ids)+1; offset++ {
				rows, total, err := repo.ListSSMCPStoreOrdersPage(ctx, tc.actor, bindings, offset, 1)
				must(t, err)
				wantCount := 0
				if offset < len(tc.ids) {
					wantCount = 1
				}
				if total != int64(len(tc.ids)) || len(rows) != wantCount {
					t.Fatalf("offset %d: total=%d rows=%d, want total=%d rows=%d", offset, total, len(rows), len(tc.ids), wantCount)
				}
				if wantCount == 1 {
					if rows[0].Order.ID != tc.ids[offset] || rows[0].Order.Buyer != tc.actor || rows[0].ProductID != products[tc.ids[offset]] {
						t.Fatalf("offset %d: wrong scoped order or product: %+v", offset, rows[0])
					}
				}
				result, err := scoped.Execute(ctx, tc.token, tc.actor, store.LegacyRequest{Action: "my_orders", Role: "buyer", Offset: offset, Limit: 1})
				must(t, err)
				page := result.(map[string]any)
				items := page["items"].([]map[string]any)
				if page["total"] != total || len(items) != wantCount || page["has_more"] != (offset+wantCount < len(tc.ids)) {
					t.Fatalf("offset %d: incorrect scoped page metadata: %+v", offset, page)
				}
				if wantCount == 1 && items[0]["id"] != tc.ids[offset] {
					t.Fatalf("offset %d: wrong projected order: %+v", offset, items[0])
				}
			}
		})
	}
}
