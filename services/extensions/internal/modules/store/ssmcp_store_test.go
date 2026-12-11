// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"encoding/json"
	"errors"
	"strings"
	"testing"
)

// Synthetic authority/funds plus the existing rollback-capable memory image.
// These tests never connect to Core/Postgres or a payment provider.
type ssmcpTestIndex struct {
	*memoryRepo
	shop       string
	faultyPage bool
}

func (r *ssmcpTestIndex) FindProduct(ctx context.Context, id string) (LocatedProduct, error) {
	row := LocatedProduct{ShopID: r.shop}
	err := r.Within(ctx, r.shop, func(tx Tx) error {
		var shop Shop
		if err := tx.Get("shops", r.shop, &shop); err != nil {
			return err
		}
		row.Owner = shop.Owner
		if err := tx.Get("products", id, &row.Product); err != nil {
			return err
		}
		var err error
		row.Variants, err = variantsFor(tx, id)
		return err
	})
	return row, err
}
func (r *ssmcpTestIndex) FindOrder(ctx context.Context, id string) (LocatedOrder, error) {
	row := LocatedOrder{ShopID: r.shop}
	err := r.Within(ctx, r.shop, func(tx Tx) error { return tx.Get("orders", id, &row.Order) })
	if row.Order.Legacy != nil {
		row.ProductID = row.Order.Legacy.ProductID
	}
	return row, err
}
func (*ssmcpTestIndex) ListPublished(context.Context, int64, string, int, int) ([]LocatedProduct, error) {
	return nil, ErrUnavailable
}
func (r *ssmcpTestIndex) ListSSMCPStoreOrdersPage(ctx context.Context, actor Account, bindings []SSMCPStoreSKU, offset, limit int) ([]LocatedOrder, int64, error) {
	matched := []LocatedOrder{}
	err := r.Within(ctx, r.shop, func(tx Tx) error {
		raws, err := tx.List("orders", "", 100)
		if err != nil {
			return err
		}
		for _, raw := range raws {
			var o Order
			if err := json.Unmarshal(raw, &o); err != nil {
				return err
			}
			allowed := false
			for _, b := range bindings {
				allowed = allowed || b.order(r.shop, o)
			}
			if r.faultyPage || o.Buyer == actor && allowed {
				matched = append(matched, LocatedOrder{ShopID: r.shop, ProductID: o.Legacy.ProductID, Order: o})
			}
		}
		return nil
	})
	if err != nil {
		return nil, 0, err
	}
	total := len(matched)
	start := min(offset, total)
	return matched[start:min(start+limit, total)], int64(total), nil
}

type ssmcpFixture struct {
	s        *SSMCPStore
	repo     *ssmcpTestIndex
	funds    *a06StateFunds
	binding  SSMCPStoreSKU
	checkout legacyCheckout
}

func ssmcpSetup(t *testing.T) *ssmcpFixture {
	t.Helper()
	ctx := context.Background()
	seller := Account{Kind: "personal", ID: 1}
	shop := ID("legacy-web-shop-v1", seller)
	repo := &ssmcpTestIndex{memoryRepo: newRepo(), shop: shop}
	funds := &a06StateFunds{}
	base, err := New(repo, &authority{}, funds)
	must(t, err)
	b := SSMCPStoreSKU{ProductID: "traffic-product", ShopID: shop, VariantID: "traffic-variant", SellerKind: "personal", SellerID: 1}
	maxBuyer := int64(10)
	p := Product{ID: b.ProductID, Title: "Synthetic SSMCP traffic", Published: true, Legacy: &LegacyProductMetadata{Status: "published", Approved: true, Visibility: "public", DefaultVariantID: "other-variant", PaymentMethods: []string{"balance"}, Template: "fixed-content", PickupLoginRequired: true, MaxQuantityPerBuyer: &maxBuyer}}
	must(t, repo.Within(ctx, shop, func(tx Tx) error {
		if err := tx.Put("shops", shop, Shop{ID: shop, Owner: seller}); err != nil {
			return err
		}
		if err := tx.Put("products", p.ID, p); err != nil {
			return err
		}
		for _, id := range []string{b.VariantID, "other-variant"} {
			price := int64(500000)
			if id == "other-variant" {
				price = 900000
			}
			v := Variant{ID: id, ProductID: p.ID, Title: id, Price: Price{Unit: "credits", Amount: price}, Quota: -1, Legacy: &LegacyVariantMetadata{Template: "fixed-content", Enabled: true, FixedContent: "synthetic private delivery"}}
			if err := tx.Put("variants", id, v); err != nil {
				return err
			}
		}
		return nil
	}))
	terms, err := base.Legacy(ctx, sellerToken, seller, LegacyRequest{Action: "save_terms", Body: ssmcpJSON(t, map[string]any{"content": "Synthetic traffic terms", "expected_version": ""})})
	must(t, err)
	must(t, repo.Within(ctx, pricePolicyScope, func(tx Tx) error {
		return tx.Put("commands", mainlandPolicyKey, mainlandPolicy{Revision: "1", Active: []SSMCPStoreSKU{b}})
	}))
	scope, err := NewSSMCPStore(base, []SSMCPStoreSKU{b})
	must(t, err)
	f := &ssmcpFixture{s: scope, repo: repo, funds: funds, binding: b, checkout: legacyCheckout{ProductID: b.ProductID, VariantID: b.VariantID, Quantity: 1, PaymentMethod: "balance", RequestKey: "ssmcp-request-1", DisclaimerVersion: "merchant-store-v1", SellerTermsVersion: terms.(map[string]any)["version"].(string), AcceptSellerTerms: true}}
	_, err = f.call(t, "accept_disclaimer", "", map[string]any{"version": "merchant-store-v1", "accepted": true})
	must(t, err)
	return f
}
func ssmcpJSON(t *testing.T, value any) json.RawMessage {
	t.Helper()
	raw, err := json.Marshal(value)
	must(t, err)
	return raw
}
func (f *ssmcpFixture) call(t *testing.T, action, id string, body any) (any, error) {
	t.Helper()
	var raw json.RawMessage
	if body != nil {
		raw = ssmcpJSON(t, body)
	}
	return f.s.Execute(context.Background(), buyerToken, Account{Kind: "personal", ID: 2}, LegacyRequest{Action: action, ID: id, Body: raw, Limit: 30})
}
func (f *ssmcpFixture) create(t *testing.T) string {
	t.Helper()
	value, err := f.call(t, "create_order", "", f.checkout)
	must(t, err)
	return value.(map[string]any)["order"].(map[string]any)["id"].(string)
}

func TestSSMCPStoreOnlyProjectsBoundVariants(t *testing.T) {
	f := ssmcpSetup(t)
	config, configErr := f.call(t, "config", "", nil)
	must(t, configErr)
	caps := config.(map[string]any)
	if caps["store_access_supported"] != false || caps["store_collections_supported"] != false || caps["store_likes_supported"] != false || caps["store_checkout_recovery_supported"] != true || caps["store_terms_supported"] != true {
		t.Fatal("unexpected scoped capabilities", caps)
	}
	value, err := f.call(t, "catalogue", "", nil)
	must(t, err)
	page := value.(map[string]any)
	items := page["items"].([]map[string]any)
	if len(items) != 1 || page["total"] != 1 || page["has_more"] != false {
		t.Fatal(page)
	}
	product := items[0]
	variants := product["variants"].([]map[string]any)
	if len(variants) != 1 || variants[0]["id"] != f.binding.VariantID || product["default_variant_id"] != f.binding.VariantID || product["price_quota"] != int64(500000) || product["buyer_purchase_remaining"] != int64(10) {
		t.Fatal(product)
	}
	_, err = f.call(t, "product", "unbound-product", nil)
	wantError(t, err, ErrNotFound)
	_, err = f.call(t, "product_terms", "unbound-product", nil)
	wantError(t, err, ErrNotFound)
	global, err := f.s.service.ProductForBuyer(context.Background(), buyerToken, 2, f.binding.ProductID)
	must(t, err)
	if len(global["variants"].([]map[string]any)) != 2 {
		t.Fatal("global product was narrowed")
	}
}

func TestSSMCPStoreChecksFrozenOrderBuyerAndSKU(t *testing.T) {
	f := ssmcpSetup(t)
	id := f.create(t)
	ctx := context.Background()
	// The generic Store seller read still works; the restricted surface must not.
	_, err := f.s.service.GetOrder(ctx, sellerToken, f.binding.ShopID, id)
	must(t, err)
	for _, who := range []struct {
		token string
		id    int64
	}{{sellerToken, 1}, {otherToken, 3}} {
		for _, action := range []string{"get_order", "pay_order", "cancel_order", "reconcile_order", "refunds", "request_refund", "cancel_refund"} {
			_, err := f.s.Execute(ctx, who.token, Account{Kind: "personal", ID: who.id}, LegacyRequest{Action: action, ID: id, Body: json.RawMessage(`{}`)})
			wantError(t, err, ErrForbidden)
		}
	}
	other := f.checkout
	other.VariantID = "other-variant"
	other.RequestKey = "unbound-order"
	_, err = f.call(t, "create_order", "", other)
	wantError(t, err, ErrForbidden)
	created, err := f.s.service.Legacy(ctx, buyerToken, Account{Kind: "personal", ID: 2}, LegacyRequest{Action: "create_order", Body: ssmcpJSON(t, other)})
	must(t, err)
	otherID := created.(map[string]any)["order"].(map[string]any)["id"].(string)
	for _, action := range []string{"get_order", "pay_order", "cancel_order", "reconcile_order", "refunds", "request_refund", "cancel_refund"} {
		_, err = f.call(t, action, otherID, map[string]any{})
		wantError(t, err, ErrForbidden)
	}
	for _, action := range []string{"decide_refund", "proactive_refund", "save_product", "my_products", "stock_list"} {
		_, err = f.call(t, action, id, map[string]any{})
		wantError(t, err, ErrForbidden)
	}
	if f.funds.execCalls.Load() != 0 {
		t.Fatal("denied operations reached money")
	}
}

func TestSSMCPStoreReplayAndRequestKeyRecoveryIgnoreLiveListingChanges(t *testing.T) {
	f := ssmcpSetup(t)
	id := f.create(t)
	must(t, f.repo.Within(context.Background(), f.binding.ShopID, func(tx Tx) error {
		var p Product
		if err := tx.Get("products", f.binding.ProductID, &p); err != nil {
			return err
		}
		p.Published = false
		return tx.Put("products", p.ID, p)
	}))
	value, err := f.call(t, "create_order", "", f.checkout)
	must(t, err)
	if value.(map[string]any)["created"] != false {
		t.Fatal("replay created another order")
	}
	value, err = f.call(t, "by_request_key", f.checkout.RequestKey, nil)
	must(t, err)
	if value.(map[string]any)["id"] != id {
		t.Fatal(value)
	}
	_, err = f.s.Execute(context.Background(), otherToken, Account{Kind: "personal", ID: 3}, LegacyRequest{Action: "by_request_key", ID: f.checkout.RequestKey})
	wantError(t, err, ErrNotFound)
	changed := f.checkout
	changed.Quantity++
	_, err = f.call(t, "create_order", "", changed)
	wantError(t, err, ErrConflict)
	changed = f.checkout
	changed.RequestKey = "brand-new-request"
	_, err = f.call(t, "create_order", "", changed)
	wantError(t, err, ErrNotFound)
	if f.funds.execCalls.Load() != 0 {
		t.Fatal("lookup or replay spent funds")
	}
}

func TestSSMCPStoreOrderPageCountsOnlyBoundBuyerOrders(t *testing.T) {
	f := ssmcpSetup(t)
	f.create(t)
	other := f.checkout
	other.VariantID = "other-variant"
	other.RequestKey = "other-sku"
	_, err := f.s.service.Legacy(context.Background(), buyerToken, Account{Kind: "personal", ID: 2}, LegacyRequest{Action: "create_order", Body: ssmcpJSON(t, other)})
	must(t, err)
	value, err := f.s.Execute(context.Background(), buyerToken, Account{Kind: "personal", ID: 2}, LegacyRequest{Action: "my_orders", Offset: 1, Limit: 1})
	must(t, err)
	page := value.(map[string]any)
	if page["total"] != int64(1) || len(page["items"].([]map[string]any)) != 0 || page["has_more"] != false {
		t.Fatal(page)
	}
	_, err = f.s.Execute(context.Background(), buyerToken, Account{Kind: "personal", ID: 2}, LegacyRequest{Action: "my_orders", Role: "seller", Limit: 30})
	wantError(t, err, ErrInvalid)
	f.repo.faultyPage = true
	_, err = f.call(t, "my_orders", "", nil)
	wantError(t, err, ErrForbidden)
}

func TestSSMCPStoreBuyerRefundLifecycleReusesOrdinaryStore(t *testing.T) {
	f := ssmcpSetup(t)
	id := f.create(t)
	_, err := f.call(t, "pay_order", id, map[string]any{})
	must(t, err)
	value, err := f.call(t, "request_refund", id, map[string]any{"request_key": "ssmcp-refund", "reason": "Synthetic refund", "mode": "full"})
	must(t, err)
	refundID := value.(map[string]any)["id"].(string)
	_, err = f.call(t, "refunds", id, nil)
	must(t, err)
	value, err = f.s.Execute(context.Background(), buyerToken, Account{Kind: "personal", ID: 2}, LegacyRequest{Action: "cancel_refund", ID: id, ChildID: refundID, Body: json.RawMessage(`{}`)})
	must(t, err)
	if value.(map[string]any)["status"] != "cancelled" {
		t.Fatal(value)
	}
	if f.funds.execCalls.Load() != 1 {
		t.Fatal("refund request/cancel executed a refund")
	}
}

func TestSSMCPStorePaymentReplayAfterRefund(t *testing.T) {
	f := ssmcpSetup(t)
	id := f.create(t)
	for range 2 {
		session, err := f.call(t, "pay_order", id, map[string]any{})
		must(t, err)
		if session.(map[string]any)["status"] != "paid" {
			t.Fatal("settled payment replay should still succeed")
		}
	}
	refund, err := f.call(t, "request_refund", id, map[string]any{"request_key": "refund-replay", "reason": "Synthetic refund", "mode": "full"})
	must(t, err)
	// Lose the approval response. Only reconciliation should advance the refund.
	f.funds.execute = func(MoneyCommand) (Receipt, error) { return Receipt{}, ErrPending }
	_, err = f.s.service.Legacy(context.Background(), sellerToken, f.binding.seller(), LegacyRequest{
		Action: "decide_refund", ID: id, ChildID: refund.(map[string]any)["id"].(string),
		Body: json.RawMessage(`{"decision":"approve"}`),
	})
	wantError(t, err, ErrPending)
	checkReplay := func(status string) {
		t.Helper()
		session, err := f.call(t, "pay_order", id, map[string]any{})
		if !errors.Is(err, ErrConflict) || session != nil {
			t.Fatalf("payment replay for %s returned session=%v err=%v", status, session, err)
		}
		order, err := f.call(t, "get_order", id, nil)
		must(t, err)
		if order.(map[string]any)["status"] != status || f.funds.execCalls.Load() != 2 || f.funds.captureCalls.Load() != 1 {
			t.Fatal("payment replay changed the order or repeated a financial operation")
		}
	}
	checkReplay("refund_pending")
	_, err = f.call(t, "reconcile_order", id, nil)
	must(t, err)
	checkReplay("refunded")
}

func TestSSMCPStorePurchaseGuardIsAtomicAndDoesNotChangeRequestHash(t *testing.T) {
	f := ssmcpSetup(t)
	p := Purchase{ShopID: f.binding.ShopID, VariantID: "other-variant", Buyer: Account{Kind: "personal", ID: 2}, Quantity: 1, Key: "direct-scope-guard", Policy: &LegacyCheckoutPolicy{Version: f.checkout.SellerTermsVersion, Accepted: true}}
	hash := ID(p)
	p.ssmcpSKU = &f.binding
	if ID(p) != hash {
		t.Fatal("private scope changed idempotency identity")
	}
	_, err := f.s.service.Purchase(context.Background(), buyerToken, p)
	wantError(t, err, ErrForbidden)
	_, err = f.repo.FindOrder(context.Background(), ID("order", p.Buyer, int64(2), p.Key))
	wantError(t, err, ErrNotFound)
	raw := strings.TrimSuffix(string(ssmcpJSON(t, f.checkout)), "}") + `,"seller_id":99}`
	_, err = f.s.Execute(context.Background(), buyerToken, Account{Kind: "personal", ID: 2}, LegacyRequest{Action: "create_order", Body: json.RawMessage(raw)})
	wantError(t, err, ErrInvalid)
}

func TestSSMCPStoreBindingsFailClosed(t *testing.T) {
	f := ssmcpSetup(t)
	for _, bindings := range [][]SSMCPStoreSKU{{f.binding, f.binding}, {{ProductID: "p", ShopID: "invalid", VariantID: "v", SellerKind: "personal", SellerID: 1}}} {
		_, err := NewSSMCPStore(f.s.service, bindings)
		if !errors.Is(err, ErrInvalid) {
			t.Fatal(err)
		}
	}
	disabled, err := NewSSMCPStore(f.s.service, nil)
	must(t, err)
	must(t, f.repo.Within(context.Background(), pricePolicyScope, func(tx Tx) error {
		return tx.Put("commands", mainlandPolicyKey, mainlandPolicy{Revision: "2"})
	}))
	value, err := disabled.Execute(context.Background(), buyerToken, Account{Kind: "personal", ID: 2}, LegacyRequest{Action: "catalogue", Limit: 30})
	must(t, err)
	if value.(map[string]any)["total"] != 0 {
		t.Fatal("empty policy must return an empty catalogue")
	}
	bindings := []SSMCPStoreSKU{f.binding}
	scope, err := NewSSMCPStore(f.s.service, bindings)
	must(t, err)
	bindings[0].VariantID = "other-variant"
	if _, ok := scope.binding(f.binding.ProductID, f.binding.VariantID); !ok {
		t.Fatal("caller mutated trusted binding")
	}
}

func (t *memoryTx) CheckMainlandSKU(b SSMCPStoreSKU) error {
	return checkMainlandSKU(&memoryTx{data: t.pricePolicy}, b)
}

func TestMainlandCatalogueExplicitApprovalAndRemoval(t *testing.T) {
	f := ssmcpSetup(t)
	ctx := context.Background()
	id := f.create(t)
	set := func(p mainlandPolicy) {
		must(t, f.repo.Within(ctx, pricePolicyScope, func(tx Tx) error {
			return tx.Put("commands", mainlandPolicyKey, p)
		}))
	}
	anonymous := func(action, id string) (any, error) {
		return f.s.Execute(ctx, "", Account{}, LegacyRequest{Action: action, ID: id, Limit: 24})
	}
	value, err := anonymous("catalogue", "")
	must(t, err)
	if value.(map[string]any)["total"] != 1 {
		t.Fatal(value)
	}
	_, err = anonymous("product", walletTopupID)
	wantError(t, err, ErrNotFound)
	_, err = anonymous("my_orders", "")
	wantError(t, err, ErrForbidden)
	set(mainlandPolicy{Revision: "2", Wallet: true, History: []SSMCPStoreSKU{f.binding}})
	value, err = anonymous("catalogue", "")
	must(t, err)
	items := value.(map[string]any)["items"].([]map[string]any)
	if len(items) != 1 || items[0]["id"] != walletTopupID {
		t.Fatal(value)
	}
	for _, action := range []string{"product", "product_terms"} {
		_, err = f.call(t, action, f.binding.ProductID, nil)
		wantError(t, err, ErrNotFound)
	}
	_, err = anonymous("product", f.binding.ProductID)
	wantError(t, err, ErrNotFound)
	_, err = f.call(t, "get_order", id, nil)
	must(t, err)
	// The original create response was lost before the admin removed this
	// SKU. Recovery must also work when only persisted history remains.
	f.s, err = NewSSMCPStore(f.s.service, nil)
	must(t, err)
	replay, err := f.call(t, "create_order", "", f.checkout)
	must(t, err)
	result := replay.(map[string]any)
	if result["created"] != false || result["order"].(map[string]any)["id"] != id {
		t.Fatal("removed listing replay did not return the original order")
	}
	changed := f.checkout
	changed.Quantity++
	_, err = f.call(t, "create_order", "", changed)
	wantError(t, err, ErrConflict)
	changed = f.checkout
	changed.VariantID = "other-variant"
	_, err = f.call(t, "create_order", "", changed)
	wantError(t, err, ErrForbidden)
	f.checkout.RequestKey = "new-key"
	_, err = f.call(t, "create_order", "", f.checkout)
	wantError(t, err, ErrForbidden)
	// An in-flight request holding the old binding also fails at commit.
	_, err = f.s.service.Purchase(ctx, buyerToken, Purchase{ssmcpSKU: &f.binding, ShopID: f.binding.ShopID, VariantID: f.binding.VariantID, Buyer: Account{Kind: "personal", ID: 2}, Key: "late", Quantity: 1})
	wantError(t, err, ErrForbidden)
}

func TestSSMCPStoreBuyerPickupAfterRemoval(t *testing.T) {
	ctx := context.Background()
	f := ssmcpSetup(t)
	// The ordinary store allows sharing this product's pickup link. The
	// mainland route still requires the original personal buyer on every read.
	must(t, f.repo.Within(ctx, f.binding.ShopID, func(tx Tx) error {
		var p Product
		if err := tx.Get("products", f.binding.ProductID, &p); err != nil {
			return err
		}
		p.Legacy.PickupLoginRequired = false
		return tx.Put("products", p.ID, p)
	}))
	f.checkout.PickupCode = "synthetic-code"
	id := f.create(t)
	_, err := f.call(t, "pickup_link", id, nil)
	wantError(t, err, ErrConflict)
	_, err = f.call(t, "pay_order", id, map[string]any{})
	must(t, err)
	// No installed SKU or active listing remains. Only the stored history
	// authorizes this buyer to recover the order.
	f.s, err = NewSSMCPStore(f.s.service, nil)
	must(t, err)
	policy := func(history ...SSMCPStoreSKU) {
		t.Helper()
		must(t, f.repo.Within(ctx, pricePolicyScope, func(tx Tx) error {
			return tx.Put("commands", mainlandPolicyKey, mainlandPolicy{Revision: "2", History: history})
		}))
	}
	policy(f.binding)
	link, err := f.call(t, "pickup_link", id, nil)
	must(t, err)
	token, ok := strings.CutPrefix(link.(map[string]any)["pickup_url"].(string), "/store/claim/")
	if !ok || !strings.HasPrefix(token, id+".") {
		t.Fatal("pickup URL did not identify the paid order")
	}
	code := map[string]string{"pickup_code": f.checkout.PickupCode}
	meta, err := f.call(t, "claim_metadata", token, nil)
	must(t, err)
	view := meta.(map[string]any)
	if view["order_id"] != id || view["pickup_login_required"] != true || view["pickup_login_satisfied"] != true || view["pickup_code_required"] != true || view["fixed_content"] != nil {
		t.Fatal("unexpected pickup metadata")
	}
	requests := []LegacyRequest{
		{Action: "pickup_link", ID: id},
		{Action: "claim_metadata", ID: token},
		{Action: "claim", ID: token, Body: ssmcpJSON(t, code)},
	}
	for _, request := range requests {
		for _, who := range []struct {
			token string
			actor Account
		}{{"", Account{}}, {sellerToken, Account{"personal", 1}}, {otherToken, Account{"personal", 3}}} {
			_, err = f.s.Execute(ctx, who.token, who.actor, request)
			wantError(t, err, ErrForbidden)
		}
	}
	policy()
	for _, request := range requests {
		_, err = f.s.Execute(ctx, buyerToken, Account{"personal", 2}, request)
		wantError(t, err, ErrForbidden)
	}
	policy(f.binding)
	_, err = f.call(t, "claim_metadata", "invalid", nil)
	wantError(t, err, ErrNotFound)
	_, err = f.call(t, "claim", token, map[string]string{"pickup_code": "incorrect"})
	wantError(t, err, ErrForbidden)
	_, err = f.call(t, "claim", token, map[string]string{"order_id": id})
	wantError(t, err, ErrInvalid)
	for range 2 {
		result, err := f.call(t, "claim", token, code)
		must(t, err)
		delivery := result.(map[string]any)
		if delivery["order_id"] != id || delivery["fixed_content"] != "synthetic private delivery" {
			t.Fatal("pickup did not return the original delivery")
		}
	}
	if f.funds.execCalls.Load() != 1 || f.funds.captureCalls.Load() != 1 {
		t.Fatal("pickup repeated a financial operation")
	}
	_, err = f.call(t, "request_refund", id, map[string]any{"request_key": "pickup-refund", "reason": "Synthetic refund", "mode": "full"})
	must(t, err)
	_, err = f.call(t, "claim", token, code)
	wantError(t, err, ErrConflict)
}
