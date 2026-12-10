package store

import (
	"context"
	"encoding/json"
	"errors"
	"strings"
	"testing"
)

func TestPickupMailFrozenTransactionAndLegacyPickup(t *testing.T) {
	ctx := context.Background()
	f, policy := limitFixture(t, 100, 10)
	ledger := &a06StateFunds{}
	var err error
	f.s, err = New(f.repo, f.auth, ledger)
	must(t, err)
	cfg := PickupSMTPConfig{Host: "smtp.example.test", Port: 465, TLSMode: "implicit", From: "store@example.test", Origin: "https://store.example.test", KeyFile: "/private/mail"}
	sender, err := NewPickupSMTP(cfg, "", nil)
	must(t, err)
	key := []byte(strings.Repeat("k", 32))
	must(t, f.s.WithPickupMail(sender, key, cfg.Origin))
	must(t, f.repo.Within(ctx, f.shop.ID, func(tx Tx) error {
		var p Product
		must(t, tx.Get("products", f.product.ID, &p))
		p.Legacy.EmailPickupLink = true
		return tx.Put("products", p.ID, p)
	}))

	req := Purchase{ShopID: f.shop.ID, VariantID: f.variant.ID, Buyer: Account{"personal", 2}, Quantity: 1, Key: "mail-free", Policy: policy, PickupEmail: "synthetic@example.test"}
	o, err := f.s.Purchase(ctx, buyerToken, req)
	must(t, err)
	var frozen pickupMailRecord
	var payload pickupMailPayload
	must(t, f.repo.Within(ctx, f.shop.ID, func(tx Tx) error { var e error; frozen, payload, e = f.s.openPickupMail(tx, f.shop.ID, o.ID); return e }))
	if payload.CreatedAt != o.Legacy.CreatedAt || payload.CreatedAt <= 0 {
		t.Fatal("mail date not frozen at order preparation")
	}
	again, err := f.s.Purchase(ctx, buyerToken, req)
	must(t, err)
	if again.ID != o.ID {
		t.Fatal("retry changed order")
	}
	must(t, f.repo.Within(ctx, f.shop.ID, func(tx Tx) error {
		var r pickupMailRecord
		must(t, tx.Get("commands", pickupMailID(o.ID), &r))
		if r != frozen {
			t.Fatal("retry changed frozen ciphertext")
		}
		return nil
	}))
	req.PickupEmail = "different@example.test"
	_, err = f.s.Purchase(ctx, buyerToken, req)
	wantError(t, err, ErrConflict)
	raw, _ := json.Marshal(frozen)
	if strings.Contains(string(raw), payload.Token) || strings.Contains(string(raw), payload.Recipient) {
		t.Fatal("plaintext in outbox")
	}
	o, err = f.s.ChangeOrder(ctx, buyerToken, OrderChange{ShopID: f.shop.ID, OrderID: o.ID, Action: "pay"})
	must(t, err)
	o, err = f.s.FinalizeDelivery(ctx, f.shop.ID, o.ID)
	must(t, err)
	fundsCommands := ledger.execCalls.Load() + ledger.captureCalls.Load()
	indexed := &a06RefundIndex{memoryRepo: f.repo, shop: f.shop.ID}
	service, err := New(indexed, f.auth, nil)
	must(t, err)
	must(t, service.WithPickupMail(sender, key, cfg.Origin))
	v, err := service.Pickup(ctx, "", 0, payload.Token, "", true)
	must(t, err)
	if v["fixed_content"] != "Synthetic delivery" {
		t.Fatal("mail bearer claim failed")
	}
	// Existing plaintext pickup records remain readable and are not migrated.
	must(t, f.repo.Within(ctx, f.shop.ID, func(tx Tx) error {
		return tx.Put("commands", ID("store-pickup-v1", o.ID), pickupLink{Token: payload.Token})
	}))
	_, err = service.Pickup(ctx, "", 0, payload.Token, "", true)
	must(t, err)
	must(t, f.repo.Within(ctx, f.shop.ID, func(tx Tx) error {
		var row Order
		must(t, tx.Get("orders", o.ID, &row))
		row.State = Refunded
		return tx.Put("orders", row.ID, row)
	}))
	_, err = service.Pickup(ctx, "", 0, payload.Token, "", true)
	if !errors.Is(err, ErrConflict) {
		t.Fatal("mail link bypassed refund")
	}
	if ledger.execCalls.Load()+ledger.captureCalls.Load() != fundsCommands {
		t.Fatal("mail/free claim touched money")
	}
}

func TestOptionalPickupEmailBindsOnlyWhenRequested(t *testing.T) {
	ctx := context.Background()
	f, policy := limitFixture(t, 100, 10)
	req := Purchase{ShopID: f.shop.ID, VariantID: f.variant.ID, Buyer: Account{"personal", 2}, Quantity: 1, Key: "optional-mail", Policy: policy, PickupEmail: "buyer@example.test"}
	_, err := f.s.Purchase(ctx, buyerToken, req)
	wantError(t, err, ErrUnavailable)
	cfg := PickupSMTPConfig{Host: "smtp.example.test", Port: 465, TLSMode: "implicit", From: "store@example.test", Origin: "https://store.example.test", KeyFile: "/private/mail"}
	sender, err := NewPickupSMTP(cfg, "", nil)
	must(t, err)
	must(t, f.s.WithPickupMail(sender, []byte(strings.Repeat("k", 32)), cfg.Origin))
	bad := req
	bad.PickupEmail = "invalid"
	_, err = f.s.Purchase(ctx, buyerToken, bad)
	wantError(t, err, ErrInvalid)
	order, err := f.s.Purchase(ctx, buyerToken, req)
	must(t, err)
	again, err := f.s.Purchase(ctx, buyerToken, req)
	must(t, err)
	if !order.Legacy.EmailPickupLink || order.ID != again.ID {
		t.Fatal("optional mail must be frozen on the original order")
	}
	req.PickupEmail = ""
	_, err = f.s.Purchase(ctx, buyerToken, req)
	wantError(t, err, ErrConflict)
	req.Key = "no-mail"
	without, err := f.s.Purchase(ctx, buyerToken, req)
	must(t, err)
	if without.Legacy.EmailPickupLink {
		t.Fatal("no mail should be scheduled without an address")
	}
}
