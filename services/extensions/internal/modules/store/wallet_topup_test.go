// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"encoding/json"
	"reflect"
	"testing"
)

func TestWalletTopupCatalogueAndCheckout(t *testing.T) {
	ctx := context.Background()
	s, err := New(&webCatalogueRepo{memoryRepo: newRepo()}, &authority{}, nil)
	must(t, err)
	product, err := s.ProductForBuyer(ctx, "", 0, walletTopupID)
	must(t, err)
	if product["record_kind"] != "wallet_topup" || product["official"] != true || product["price_quota"] != nil ||
		product["purchase_login_required"] != true || !reflect.DeepEqual(product["payment_methods"], []string{}) {
		t.Fatal(product)
	}
	for _, text := range []string{"", "TOP UP", "Wallet top-up", "余额充值", "儲值", "ウォレット", "portefeuille", "кошелька", "Nạp tiền"} {
		items, err := s.CatalogueForViewer(ctx, "", 0, CatalogueQuery{Text: text, Limit: 24, IncludeWalletTopup: true})
		must(t, err)
		if len(items) != 1 || !reflect.DeepEqual(product, items[0]) {
			t.Fatalf("query %q: %v", text, items)
		}
	}
	yes, no := true, false
	for _, q := range []CatalogueQuery{
		{Text: "unrelated"}, {Seller: 7}, {CategoryID: "00000000-0000-4000-8000-000000000001"},
		{Tag: "other"}, {Stock: "out_of_stock"}, {AutoDelivery: &no}, {GuestPurchase: &yes}, {AIProcessing: &yes},
	} {
		if matchesWalletTopup(q) {
			t.Fatal("unrelated filter matched wallet product", q)
		}
	}
	_, err = s.ProductForBuyer(ctx, buyerToken, 1, walletTopupID)
	wantError(t, err, ErrForbidden)
	buyer := Account{Kind: "personal", ID: 2}
	for _, method := range []string{"balance", "free"} {
		body, err := json.Marshal(legacyCheckout{ProductID: walletTopupID, Quantity: 1, PaymentMethod: method, RequestKey: "checkout-test"})
		must(t, err)
		_, err = s.Legacy(ctx, buyerToken, buyer, LegacyRequest{Action: "create_order", Body: body})
		wantError(t, err, ErrForbidden)
	}
	_, err = s.Purchase(ctx, buyerToken, Purchase{Buyer: buyer, VariantID: walletTopupID, Quantity: 1, Key: "checkout-test"})
	wantError(t, err, ErrForbidden)
}
