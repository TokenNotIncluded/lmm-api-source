// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"encoding/json"
	"errors"
	"slices"
)

const mainlandPolicyKey = "mainland-products-v1"
const mainlandProductLimit = 64

// Only product IDs cross the admin API. Shop, seller and variant bindings
// always come from the reviewed Store records, never from a client.
type mainlandSelection struct {
	ProductIDs []string `json:"product_ids"`
	Revision   string   `json:"revision"`
}

type mainlandPolicy struct {
	Revision string          `json:"revision"`
	Active   []SSMCPStoreSKU `json:"active"`
	History  []SSMCPStoreSKU `json:"history"`
	Wallet   bool            `json:"wallet"`
}

func (p mainlandPolicy) selection() mainlandSelection {
	ids := []string{}
	if p.Wallet {
		ids = append(ids, walletTopupID)
	}
	for _, b := range p.Active {
		if !slices.Contains(ids, b.ProductID) {
			ids = append(ids, b.ProductID)
		}
	}
	return mainlandSelection{ProductIDs: ids, Revision: p.Revision}
}

func readMainlandPolicy(tx Tx) (mainlandPolicy, error) {
	var p mainlandPolicy
	err := tx.Get("commands", mainlandPolicyKey, &p)
	if errors.Is(err, ErrNotFound) {
		return mainlandPolicy{Revision: "0"}, nil
	}
	if err != nil {
		return mainlandPolicy{}, err
	}
	if !Key(p.Revision) || len(p.selection().ProductIDs) > mainlandProductLimit ||
		validateMainlandBindings(slices.Concat(p.Active, p.History)) != nil {
		return mainlandPolicy{}, ErrUnavailable
	}
	return p, nil
}

func (s *Service) mainlandPolicy(ctx context.Context) (mainlandPolicy, error) {
	var p mainlandPolicy
	err := s.repo.Within(ctx, pricePolicyScope, func(tx Tx) error {
		var err error
		p, err = readMainlandPolicy(tx)
		return err
	})
	return p, err
}

// Resolve additions outside the policy transaction. A merchant edit or
// delisting must still pass the live buyer checks on reads and purchases.
func (s *Service) mainlandProductBindings(ctx context.Context, id string) ([]SSMCPStoreSKU, error) {
	row, err := s.LocateProduct(ctx, id)
	if err != nil {
		return nil, err
	}
	if row.Product.ID != id || row.Product.Legacy == nil || row.Product.Legacy.TestMode {
		return nil, ErrInvalid
	}
	view, err := s.publicLegacyView(row, true)
	if err != nil {
		return nil, err
	}
	if view["trading_paused"] != false || len(row.Product.Legacy.PaymentMethods) == 0 {
		return nil, ErrInvalid
	}
	var bindings []SSMCPStoreSKU
	for _, v := range row.Variants {
		if v.ProductID != id {
			return nil, ErrInvalid
		}
		if v.Legacy.Enabled && validListingPrice(v.Price.Amount, row.listingFloor()) {
			bindings = append(bindings, SSMCPStoreSKU{
				ProductID: id, ShopID: row.ShopID, VariantID: v.ID,
				SellerKind: row.Owner.Kind, SellerID: row.Owner.ID,
			})
		}
	}
	if len(bindings) == 0 {
		return nil, ErrInvalid
	}
	return bindings, nil
}

func (s *Service) adminMainlandProducts(ctx context.Context, token string, r LegacyRequest) (any, error) {
	auth, ok := s.auth.(administrativeAuthority)
	if !ok {
		return nil, ErrUnavailable
	}
	if _, err := auth.CheckAdmin(ctx, token, true); err != nil {
		return nil, err
	}
	current, err := s.mainlandPolicy(ctx)
	if err != nil {
		return nil, err
	}
	if r.Action == "mainland_products" {
		return current.selection(), nil
	}
	var in mainlandSelection
	var keys map[string]json.RawMessage
	if legacyDecode(r.Body, &in) != nil || in.ProductIDs == nil || len(in.ProductIDs) > mainlandProductLimit ||
		!Key(in.Revision) || json.Unmarshal(r.Body, &keys) != nil || len(keys) != 2 || keys["product_ids"] == nil || keys["revision"] == nil {
		return nil, ErrInvalid
	}
	if current.Revision != in.Revision {
		return nil, ErrConflict
	}
	// Saving unrelated changes cannot silently admit newly created variants.
	approved := make(map[string][]SSMCPStoreSKU)
	for _, b := range current.Active {
		approved[b.ProductID] = append(approved[b.ProductID], b)
	}
	var next mainlandPolicy
	seen := make(map[string]bool)
	for _, id := range in.ProductIDs {
		if !Key(id) || seen[id] {
			return nil, ErrInvalid
		}
		seen[id] = true
		if id == walletTopupID {
			next.Wallet = true
			continue
		}
		bindings := approved[id]
		if len(bindings) == 0 {
			bindings, err = s.mainlandProductBindings(ctx, id)
			if err != nil {
				return nil, err
			}
		}
		next.Active = append(next.Active, bindings...)
	}
	// Removed SKUs remain usable only to recover already-created orders.
	active := make(map[SSMCPStoreSKU]bool, len(next.Active))
	for _, b := range next.Active {
		active[b] = true
	}
	for _, b := range slices.Concat(current.Active, current.History) {
		if !active[b] {
			next.History = append(next.History, b)
		}
	}
	if validateMainlandBindings(slices.Concat(next.Active, next.History)) != nil {
		return nil, ErrInvalid
	}
	next.Revision, err = legacyRandomID()
	if err != nil {
		return nil, err
	}
	err = s.repo.Within(ctx, pricePolicyScope, func(tx Tx) error {
		latest, err := readMainlandPolicy(tx)
		if err != nil {
			return err
		}
		if latest.Revision != in.Revision {
			return ErrConflict
		}
		return tx.Put("commands", mainlandPolicyKey, next)
	})
	if err != nil {
		return nil, err
	}
	return next.selection(), nil
}
