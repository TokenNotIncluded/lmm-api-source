// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"encoding/json"
	"errors"
	"slices"
	"sync"
	"testing"
)

type mainlandAdmin struct{ *authority }

func (a mainlandAdmin) CheckAdmin(_ context.Context, token string, root bool) (int64, error) {
	if !root || token != sellerToken {
		return 0, ErrForbidden
	}
	return 1, nil
}

func mainlandSetup(t *testing.T) *ssmcpFixture {
	t.Helper()
	f := ssmcpSetup(t)
	// Start with no selection, unlike the pre-approved traffic fixture.
	delete(f.repo.data[pricePolicyScope], "commands/"+mainlandPolicyKey)
	f.s.service.auth = mainlandAdmin{&authority{}}
	return f
}

func TestMainlandProductsRequireRootAndExplicitSelection(t *testing.T) {
	f := mainlandSetup(t)
	s := f.s.service
	ctx := context.Background()
	admin, buyer := Account{"personal", 1}, Account{"personal", 2}
	get := LegacyRequest{Action: "mainland_products"}
	save := LegacyRequest{Action: "save_mainland_products", Body: json.RawMessage(`{"product_ids":["wallet-topup"],"revision":"0"}`)}
	for _, req := range []LegacyRequest{get, save} {
		_, err := s.Legacy(ctx, buyerToken, buyer, req)
		wantError(t, err, ErrForbidden)
	}
	for _, raw := range []string{
		`{}`, `{"revision":"0"}`, `{"product_ids":null,"revision":"0"}`, `{"product_ids":[]}`,
		`{"product_ids":["wallet-topup","wallet-topup"],"revision":"0"}`,
		`{"product_ids":[""],"revision":"0"}`, `{"product_ids":[],"revision":"0","active":[]}`,
		`{"product_ids":[],"Revision":"0"}`,
	} {
		_, err := s.Legacy(ctx, sellerToken, admin, LegacyRequest{Action: save.Action, Body: json.RawMessage(raw)})
		wantError(t, err, ErrInvalid)
	}
	value, err := s.Legacy(ctx, sellerToken, admin, get)
	must(t, err)
	initial := value.(mainlandSelection)
	if initial.Revision != "0" || initial.ProductIDs == nil || len(initial.ProductIDs) != 0 {
		t.Fatal(initial)
	}
	_, err = s.Legacy(ctx, sellerToken, admin, LegacyRequest{Action: save.Action, Body: ssmcpJSON(t, mainlandSelection{make([]string, 65), "0"})})
	wantError(t, err, ErrInvalid)
	_, err = s.Legacy(ctx, sellerToken, admin, LegacyRequest{Action: save.Action, Body: json.RawMessage(`{"product_ids":["wallet-topup","gone"],"revision":"0"}`)})
	wantError(t, err, ErrNotFound)
	// Concurrent updates based on the same revision cannot overwrite each other.
	var wg sync.WaitGroup
	results := make(chan error, 2)
	for range 2 {
		wg.Go(func() {
			_, err := s.Legacy(ctx, sellerToken, admin, save)
			results <- err
		})
	}
	wg.Wait()
	first, second := <-results, <-results
	if !(first == nil && errors.Is(second, ErrConflict) || second == nil && errors.Is(first, ErrConflict)) {
		t.Fatal(first, second)
	}
	p, err := s.mainlandPolicy(ctx)
	must(t, err)
	if !p.Wallet || len(p.Active) != 0 || p.Revision == "0" {
		t.Fatal(p)
	}
}

func TestMainlandProductsFreezeBindingsAndArchiveWithoutDuplicates(t *testing.T) {
	f := mainlandSetup(t)
	s := f.s.service
	ctx := context.Background()
	revision := "0"
	id := f.binding.ProductID
	update := func(ids ...string) mainlandPolicy {
		t.Helper()
		input := mainlandSelection{append([]string{}, ids...), revision}
		value, err := s.Legacy(ctx, sellerToken, Account{"personal", 1}, LegacyRequest{Action: "save_mainland_products", Body: ssmcpJSON(t, input)})
		must(t, err)
		saved := value.(mainlandSelection)
		if saved.Revision == revision || !slices.Equal(saved.ProductIDs, ids) {
			t.Fatal(saved)
		}
		revision = saved.Revision
		p, err := s.mainlandPolicy(ctx)
		must(t, err)
		return p
	}
	first := update(id)
	if len(first.Active) != 2 || !slices.Contains(first.Active, f.binding) || len(first.History) != 0 {
		t.Fatal(first)
	}
	must(t, f.repo.Within(ctx, f.repo.shop, func(tx Tx) error {
		var v Variant
		if err := tx.Get("variants", f.binding.VariantID, &v); err != nil {
			return err
		}
		v.ID = "new-variant"
		return tx.Put("variants", v.ID, v)
	}))
	if p := update(walletTopupID, id); !p.Wallet || !slices.Equal(p.Active, first.Active) {
		t.Fatal("unrelated update admitted a new variant", p)
	}
	for i := range 3 {
		removed := update()
		if removed.Wallet || len(removed.Active) != 0 || len(removed.History) != min(2+i, 3) {
			t.Fatal(removed)
		}
		reselected := update(id)
		if len(reselected.Active) != 3 || len(reselected.History) != 0 {
			t.Fatal(reselected)
		}
	}
}

func TestMainlandProductsRejectIneligibleAdditions(t *testing.T) {
	for name, change := range map[string]func(*Product){
		"draft":      func(p *Product) { p.Published = false },
		"unapproved": func(p *Product) { p.Legacy.Approved = false },
		"private":    func(p *Product) { p.Legacy.Visibility = "private" },
		"registered": func(p *Product) { p.Legacy.Visibility = "registered" },
		"test":       func(p *Product) { p.Legacy.TestMode = true },
		"sold out":   func(p *Product) { p.Legacy.SaleLimit = new(int64) },
	} {
		t.Run(name, func(t *testing.T) {
			f := mainlandSetup(t)
			ctx := context.Background()
			must(t, f.repo.Within(ctx, f.repo.shop, func(tx Tx) error {
				var p Product
				if err := tx.Get("products", f.binding.ProductID, &p); err != nil {
					return err
				}
				change(&p)
				return tx.Put("products", p.ID, p)
			}))
			in := mainlandSelection{[]string{f.binding.ProductID}, "0"}
			_, err := f.s.service.Legacy(ctx, sellerToken, Account{"personal", 1}, LegacyRequest{Action: "save_mainland_products", Body: ssmcpJSON(t, in)})
			if !errors.Is(err, ErrInvalid) && !errors.Is(err, ErrNotFound) {
				t.Fatal(err)
			}
		})
	}
}

func TestMainlandOrdinaryStoreApprovalAndRevocation(t *testing.T) {
	f := mainlandSetup(t)
	s := f.s.service
	var err error
	f.s, err = NewSSMCPStore(s, nil)
	must(t, err)
	ctx := context.Background()
	revision := "0"
	save := func(ids []string) {
		t.Helper()
		req := LegacyRequest{Action: "save_mainland_products", Body: ssmcpJSON(t, mainlandSelection{ids, revision})}
		result, err := s.Legacy(ctx, sellerToken, Account{"personal", 1}, req)
		must(t, err)
		revision = result.(mainlandSelection).Revision
	}
	check := func(total int) {
		t.Helper()
		result, err := f.s.Execute(ctx, "", Account{}, LegacyRequest{Action: "catalogue", Limit: 24})
		must(t, err)
		if result.(map[string]any)["total"] != total {
			t.Fatal(result)
		}
		_, err = f.s.Execute(ctx, "", Account{}, LegacyRequest{Action: "product", ID: f.binding.ProductID})
		if total == 0 {
			wantError(t, err, ErrNotFound)
		} else {
			must(t, err)
		}
	}
	check(0)
	save([]string{f.binding.ProductID})
	check(1)
	order := f.create(t)
	save([]string{})
	check(0)
	_, err = f.call(t, "get_order", order, nil)
	must(t, err)
	f.checkout.RequestKey = "new-after-removal"
	_, err = f.call(t, "create_order", "", f.checkout)
	wantError(t, err, ErrForbidden)
}
