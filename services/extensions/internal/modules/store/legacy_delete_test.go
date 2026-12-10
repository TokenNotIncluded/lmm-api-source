// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"encoding/json"
	"testing"
)

func TestLegacyDeleteActiveProduct(t *testing.T) {
	for _, status := range []string{"published", "pending"} {
		t.Run(status, func(t *testing.T) {
			ctx := context.Background()
			seller := Account{"personal", 1}
			repo := &stockCatalogueIndex{memoryRepo: newRepo(), shop: ID("legacy-web-shop-v1", seller)}
			s, err := New(repo, &authority{}, nil)
			must(t, err)
			must(t, s.WithStockKey(make([]byte, 32)))
			input, err := json.Marshal(LegacyProductInput{Title: "Synthetic listing", PriceQuota: 500000, Template: "card-key", PaymentMethods: []string{"balance"}, PickupLoginRequired: true})
			must(t, err)
			saved, err := s.Legacy(ctx, sellerToken, seller, LegacyRequest{Action: "save_product", Body: input})
			must(t, err)
			id := saved.(map[string]any)["id"].(string)
			must(t, repo.Within(ctx, repo.shop, func(tx Tx) error {
				var p Product
				if err := tx.Get("products", id, &p); err != nil {
					return err
				}
				p.Published = status == "published"
				p.Legacy.Status, p.Legacy.Approved = status, p.Published
				p.AIReview.Token = "outstanding-review"
				return tx.Put("products", id, p)
			}))
			remove := LegacyRequest{Action: "delete_product", ID: id}
			_, err = s.Legacy(ctx, otherToken, Account{"personal", 3}, remove)
			wantError(t, err, ErrForbidden)
			for range 2 {
				_, err = s.Legacy(ctx, sellerToken, seller, remove)
				must(t, err)
			}
			row, err := repo.FindProduct(ctx, id)
			must(t, err)
			if row.Product.Published || row.Product.Legacy.Status != "deleted" || row.Product.AIReview.Token == "outstanding-review" || len(row.Variants) != 1 {
				t.Fatal("delete did not retire the listing and review while retaining inventory")
			}
			for _, action := range []string{"draft_product", "preview_product", "fixed_content"} {
				_, err = s.Legacy(ctx, sellerToken, seller, LegacyRequest{Action: action, ID: id, ChildID: row.Variants[0].ID})
				wantError(t, err, ErrNotFound)
			}
			_, err = s.PublicProduct(ctx, id)
			wantError(t, err, ErrNotFound)
		})
	}
}

func TestLegacyDeliveryCapabilities(t *testing.T) {
	s := &Service{repo: newRepo()}
	config, err := s.PublicConfig(context.Background())
	must(t, err)
	if config["store_random_delivery_supported"] != false {
		t.Fatal("unsupported random delivery must not be offered by the seller form")
	}
	in := LegacyProductInput{Title: "Synthetic listing", PriceQuota: 500000, Template: "card-key", PaymentMethods: []string{"balance"}, PickupLoginRequired: true, DeliveryStrategy: "sequential"}
	must(t, validateLegacyInput(in))
	in.DeliveryStrategy = "random"
	wantError(t, validateLegacyInput(in), ErrUnavailable)
}
