// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"testing"
)

func TestRetiredPromotionCodeCannotCreateAnOrder(t *testing.T) {
	ctx := context.Background()
	f, policy := limitFixture(t, 100, 10)
	const code = "SYNTHETIC25"
	must(t, f.repo.Within(ctx, f.shop.ID, func(tx Tx) error {
		return tx.Put("commands", "@web:promotions:"+f.product.ID, map[string]any{
			"items": []map[string]any{{"code": code, "status": "active", "discount_bps": 2500}},
		})
	}))
	p := Purchase{ShopID: f.shop.ID, VariantID: f.variant.ID, Buyer: Account{"personal", 2}, Quantity: 2, Key: "coupon-original", Policy: policy, PromotionCode: code}
	_, err := f.s.Purchase(ctx, buyerToken, p)
	wantError(t, err, ErrInvalid)
	if len(f.funds.commands) != 0 {
		t.Fatal("retired coupon moved funds")
	}
	p.PromotionCode = ""
	order, err := f.s.Purchase(ctx, buyerToken, p)
	must(t, err)
	if order.UnitPrice.Amount != 500001 || order.Total.Amount != 1000002 {
		t.Fatalf("ordinary checkout price changed: %+v", order)
	}
}
