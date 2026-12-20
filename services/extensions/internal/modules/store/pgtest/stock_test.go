// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package pgtest

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"sync"
	"testing"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/store"
)

// Real PostgreSQL shop transactions, with the existing synthetic authority and
// funds port. Real Core money and Session HTTP are verified separately.
func TestPostgresLegacyStockFiniteInventory(t *testing.T) {
	db := legacyDatabase(t)
	repo, err := store.NewPostgres(db)
	must(t, err)
	ledger := &recoveryPort{receipts: map[string]store.Receipt{}}
	s, err := store.New(repo, legacyAuthority{}, ledger)
	must(t, err)
	key := make([]byte, 32)
	must(t, s.WithStockKey(key))
	must(t, s.LimitNewPurchasesToCardKeys(nil))
	ctx := context.Background()
	body := func(v any) json.RawMessage { b, e := json.Marshal(v); must(t, e); return b }
	call := func(token string, r store.LegacyRequest) (any, error) {
		return s.Legacy(ctx, token, store.Account{Kind: "personal", ID: map[string]int64{"seller": 1, "buyer": 2, "outsider": 3, "admin": 4}[token]}, r)
	}
	invoke := func(token string, r store.LegacyRequest) map[string]any {
		t.Helper()
		v, e := call(token, r)
		must(t, e)
		if v == nil {
			return nil
		}
		return v.(map[string]any)
	}
	terms := invoke("seller", store.LegacyRequest{Action: "save_terms", Body: body(map[string]any{"content": "Synthetic stock terms", "expected_version": ""})})
	p := invoke("seller", store.LegacyRequest{Action: "save_product", Body: body(map[string]any{"title": "Finite codes", "price_quota": 500000, "template": "card-key", "payment_methods": []string{"balance"}, "pickup_login_required": true})})
	id := p["id"].(string)
	variant := p["default_variant_id"].(string)
	in := body(map[string]any{"items": []string{"SYNTHETIC-CODE", "SYNTHETIC-CODE"}, "request_key": "import-one"})
	for i := 0; i < 2; i++ {
		invoke("seller", store.LegacyRequest{Action: "stock_add", ID: id, Body: in})
	}
	_, err = call("seller", store.LegacyRequest{Action: "stock_add", ID: id, Body: body(map[string]any{"items": []string{"different"}, "request_key": "import-one"})})
	if !errors.Is(err, store.ErrConflict) {
		t.Fatal("conflicting import accepted", err)
	}
	list := invoke("seller", store.LegacyRequest{Action: "stock_list", ID: id, Limit: 20})
	if len(list["items"].([]map[string]any)) != 2 {
		t.Fatal("import replay changed stock")
	}
	raw := string(body(list))
	if strings.Contains(raw, "SYNTHETIC-CODE") || strings.Contains(raw, "ciphertext") {
		t.Fatal("private inventory leaked")
	}
	for _, item := range list["items"].([]map[string]any) {
		invoke("seller", store.LegacyRequest{Action: "stock_remove", ID: id, StockID: item["id"].(string)})
	}
	generate := store.LegacyRequest{Action: "stock_generate", ID: id, Body: body(map[string]any{"count": 2, "request_key": "generate-once"})}
	first := invoke("seller", generate)
	cards, ok := first["items"].([]string)
	if first["generated"] != true || !ok || len(cards) != 2 || cards[0] == cards[1] {
		t.Fatal("failed to receive distinct new cards")
	}
	replay := invoke("seller", generate)
	if _, ok := replay["items"]; replay["generated"] != false || ok {
		t.Fatal("generator replay exposed plaintext")
	}
	invoke("seller", store.LegacyRequest{Action: "submit_product", ID: id})
	invoke("admin", store.LegacyRequest{Action: "review_product", ID: id, Body: body(map[string]any{"approve": true})})
	invoke("buyer", store.LegacyRequest{Action: "accept_disclaimer", Body: body(map[string]any{"version": "merchant-store-v1", "accepted": true})})
	makeOrder := func(key string) store.LegacyRequest {
		return store.LegacyRequest{Action: "create_order", Body: body(map[string]any{"product_id": id, "quantity": 1, "payment_method": "balance", "request_key": key, "disclaimer_version": "merchant-store-v1", "seller_terms_version": terms["version"], "accept_seller_terms": true})}
	}
	noKey, err := store.New(repo, legacyAuthority{}, &funds{seen: map[string]store.Receipt{}})
	must(t, err)
	_, err = noKey.Legacy(ctx, "buyer", store.Account{Kind: "personal", ID: 2}, makeOrder("no-key"))
	if !errors.Is(err, store.ErrUnavailable) {
		t.Fatal("missing key reserved stock", err)
	}
	pub, err := noKey.PublicProduct(ctx, id)
	must(t, err)
	if pub["trading_paused"] != true {
		t.Fatal("missing key advertised purchases")
	}
	var wg sync.WaitGroup
	type checkoutResult struct {
		value any
		err   error
	}
	results := make(chan checkoutResult, 6)
	for i := 0; i < 6; i++ {
		r := makeOrder(fmt.Sprintf("order-%d", i))
		wg.Add(1)
		go func() {
			defer wg.Done()
			v, e := call("buyer", r)
			results <- checkoutResult{value: v, err: e}
		}()
	}
	wg.Wait()
	close(results)
	var orderIDs []string
	for result := range results {
		if result.err == nil {
			orderIDs = append(orderIDs, result.value.(map[string]any)["order"].(map[string]any)["id"].(string))
		} else if !errors.Is(result.err, store.ErrSoldOut) {
			t.Fatal("unexpected checkout rejection", result.err)
		}
	}
	if len(orderIDs) != 2 {
		t.Fatalf("finite inventory issued %d orders", len(orderIDs))
	}
	var count, distinct int
	must(t, db.QueryRow(`SELECT count(*),count(DISTINCT body->>'order_id') FROM lmm_store.stock_items WHERE body->>'variant_id'=$1 AND body->>'state'='reserved'`, variant).Scan(&count, &distinct))
	if count != 2 || distinct != 2 {
		t.Fatalf("stock assigned more than once count=%d orders=%d", count, distinct)
	}
	received := map[string]bool{}
	for i, orderID := range orderIDs {
		invoke("buyer", store.LegacyRequest{Action: "pay_order", ID: orderID, Body: json.RawMessage(`{}`)})
		// Payment must finish delivery and settlement before the buyer ever requests pickup.
		paid, err := repo.FindOrder(ctx, orderID)
		must(t, err)
		if paid.Order.State != store.Settled || !paid.Order.Delivered {
			t.Fatalf("payment did not complete automatic delivery: state=%s delivered=%t", paid.Order.State, paid.Order.Delivered)
		}
		var delivered int
		must(t, db.QueryRowContext(ctx, `SELECT count(*) FROM lmm_store.stock_items WHERE body->>'order_id'=$1 AND body->>'state'='delivered'`, orderID).Scan(&delivered))
		if delivered != 1 || ledger.payEffects != i+1 || ledger.captureEffects != i+1 {
			t.Fatalf("automatic payment/delivery effects: stock=%d pay=%d capture=%d", delivered, ledger.payEffects, ledger.captureEffects)
		}
		link := invoke("buyer", store.LegacyRequest{Action: "pickup_link", ID: orderID})["pickup_url"].(string)
		token := strings.TrimPrefix(link, "/store/claim/")
		pickup, err := s.Pickup(ctx, "buyer", 2, token, "", true)
		must(t, err)
		items := pickup["items"].([]string)
		if len(items) != 1 || received[items[0]] {
			t.Fatal("buyer did not receive one distinct stock unit")
		}
		received[items[0]] = true
		invoke("buyer", store.LegacyRequest{Action: "pay_order", ID: orderID, Body: json.RawMessage(`{}`)})
		replayed, err := s.Pickup(ctx, "buyer", 2, token, "", true)
		must(t, err)
		same := replayed["items"].([]string)
		if len(same) != 1 || same[0] != items[0] {
			t.Fatal("buyer replay changed the assigned card")
		}
	}
	if ledger.payEffects != 2 || ledger.captureEffects != 2 {
		t.Fatal("buyer replay added or lost a payment or settlement")
	}
	if !received[cards[0]] || !received[cards[1]] {
		t.Fatal("pre-generated cards differ from buyer delivery")
	}
	_, err = call("outsider", store.LegacyRequest{Action: "stock_list", ID: id, Limit: 20})
	if !errors.Is(err, store.ErrForbidden) {
		t.Fatal("foreign seller inventory read", err)
	}
}

// Seed supported stock through the production merchant entry point.
func seedMerchantCards(t *testing.T, ctx context.Context, service *store.Service, product, content string, count int) {
	t.Helper()
	must(t, service.WithStockKey(make([]byte, 32)))
	must(t, service.LimitNewPurchasesToCardKeys(nil))
	items := make([]string, count)
	for i := range items {
		items[i] = content
	}
	input, err := json.Marshal(map[string]any{"items": items, "request_key": "fixture-stock"})
	must(t, err)
	_, err = service.Legacy(ctx, "seller", store.Account{Kind: "personal", ID: 1}, store.LegacyRequest{Action: "stock_add", ID: product, Body: input})
	must(t, err)
}

func TestPostgresHistoricalFixedContentPickupSurvivesCardOnly(t *testing.T) {
	db := legacyDatabase(t)
	repo, err := store.NewPostgres(db)
	must(t, err)
	service, err := store.New(repo, legacyAuthority{}, nil)
	must(t, err)
	must(t, service.LimitNewPurchasesToCardKeys(nil))
	ctx := context.Background()
	const shopID = "historical-shop"
	const productID = "historical-product"
	const variantID = "historical-variant"
	const secret = "SYNTHETIC_HISTORICAL_DELIVERY"
	buyer := store.Account{Kind: "personal", ID: 2}
	seller := store.Account{Kind: "personal", ID: 1}
	ownerOnly := true
	orderID := store.ID("historical-checkout-before-card-only")
	totals := store.Price{Amount: 500000, Unit: "credits"}
	must(t, repo.Within(ctx, shopID, func(tx store.Tx) error {
		if err := tx.Put("shops", shopID, store.Shop{ID: shopID, Owner: seller, Title: "Historical seller"}); err != nil {
			return err
		}
		return tx.Put("orders", orderID, store.Order{
			ID: orderID, Quantity: 1, VariantID: variantID, Buyer: buyer, Seller: seller, CreatedBy: buyer.ID,
			UnitPrice: totals, Total: totals, State: store.Settled, Delivered: true, Delivery: secret,
			Legacy: &store.LegacyOrderMetadata{ProductID: productID, PaymentMethod: "balance", DeliveryTemplate: "fixed-content", PickupLoginRequired: &ownerOnly},
		})
	}))
	value, err := service.Legacy(ctx, "buyer", buyer, store.LegacyRequest{Action: "pickup_link", ID: orderID})
	must(t, err)
	token := strings.TrimPrefix(value.(map[string]any)["pickup_url"].(string), "/store/claim/")
	if _, err := service.Pickup(ctx, "seller", 1, token, "", true); !errors.Is(err, store.ErrNotFound) {
		t.Fatal("seller cannot collect the buyer's historical order", err)
	}
	got, err := service.Pickup(ctx, "buyer", 2, token, "", true)
	must(t, err)
	if got["fixed_content"] != secret {
		t.Fatal("historical fixed delivery lost buyer pickup")
	}
}
