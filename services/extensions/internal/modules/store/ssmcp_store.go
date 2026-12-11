// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"encoding/hex"
	"errors"
	"slices"
	"strings"
)

// SSMCPStoreSKU mirrors an installation-owner-reviewed Core relay binding.
// SellerID is the Store personal/team identity, not a Core storage account ID.
// This allowlist never grants traffic; the existing Core settlement does that.
type SSMCPStoreSKU struct {
	ProductID  string `toml:"product_id" json:"product_id"`
	ShopID     string `toml:"shop_id" json:"shop_id"`
	VariantID  string `toml:"variant_id" json:"variant_id"`
	SellerKind string `toml:"seller_kind" json:"seller_kind"`
	SellerID   int64  `toml:"seller_id" json:"seller_id"`
}

func (b SSMCPStoreSKU) seller() Account { return Account{Kind: b.SellerKind, ID: b.SellerID} }
func (b SSMCPStoreSKU) product(row LocatedProduct) bool {
	return row.ShopID == b.ShopID && row.Product.ID == b.ProductID && row.Owner == b.seller()
}
func (b SSMCPStoreSKU) order(shop string, o Order) bool {
	return shop == b.ShopID && o.VariantID == b.VariantID && o.Seller == b.seller()
}

func ValidateSSMCPStoreSKUs(bindings []SSMCPStoreSKU) error {
	if len(bindings) > 64 {
		return ErrInvalid
	}
	return validateMainlandBindings(bindings)
}

func validateMainlandBindings(bindings []SSMCPStoreSKU) error {
	seen := map[[2]string]bool{}
	products := map[string]SSMCPStoreSKU{}
	for _, b := range bindings {
		decoded, err := hex.DecodeString(b.ShopID)
		if err != nil || len(decoded) != 32 || b.ShopID != strings.ToLower(b.ShopID) || !Key(b.ProductID) || !Key(b.VariantID) || !b.seller().Valid() {
			return ErrInvalid
		}
		key := [2]string{b.ShopID, b.VariantID}
		if seen[key] {
			return ErrInvalid
		}
		seen[key] = true
		if prior, ok := products[b.ProductID]; ok && (prior.ShopID != b.ShopID || prior.seller() != b.seller()) {
			return ErrInvalid
		}
		products[b.ProductID] = b
	}
	return nil
}

type SSMCPStore struct {
	service  *Service
	bindings []SSMCPStoreSKU
	orders   []SSMCPStoreSKU
	wallet   bool
}

func NewSSMCPStore(service *Service, bindings []SSMCPStoreSKU) (*SSMCPStore, error) {
	if err := ValidateSSMCPStoreSKUs(bindings); err != nil {
		return nil, err
	}
	if len(bindings) > 0 && service == nil {
		return nil, ErrUnavailable
	}
	return &SSMCPStore{service: service, bindings: append([]SSMCPStoreSKU(nil), bindings...)}, nil
}

func (s *SSMCPStore) binding(product, variant string) (SSMCPStoreSKU, bool) {
	for _, b := range s.bindings {
		if b.ProductID == product && b.VariantID == variant {
			return b, true
		}
	}
	return SSMCPStoreSKU{}, false
}

func (s *SSMCPStore) permitsOrder(shop string, o Order) bool {
	for _, b := range s.orders {
		if b.order(shop, o) {
			return true
		}
	}
	return false
}

func (s *SSMCPStore) buyerOrder(ctx context.Context, token string, actor Account, id string) (LocatedOrder, error) {
	row, err := s.service.LocateOrder(ctx, id)
	if err != nil {
		return LocatedOrder{}, err
	}
	o, err := s.service.GetOrder(ctx, token, row.ShopID, row.Order.ID)
	if err != nil {
		return LocatedOrder{}, err
	}
	// Generic Store reads also permit sellers. This surface permits only the
	// current personal buyer, using the order's frozen seller and variant.
	if o.ID != id || o.Buyer != actor || !s.permitsOrder(row.ShopID, o) {
		return LocatedOrder{}, ErrForbidden
	}
	row.Order = o
	return row, nil
}

func (s *SSMCPStore) product(ctx context.Context, token string, user int64, id string) (map[string]any, error) {
	if id == walletTopupID {
		if s.wallet {
			return walletTopupProduct(), nil
		}
		return nil, ErrNotFound
	}
	configured := false
	for _, b := range s.bindings {
		configured = configured || b.ProductID == id
	}
	if !configured {
		return nil, ErrNotFound
	}
	row, err := s.service.LocateProduct(ctx, id)
	if err != nil {
		return nil, err
	}
	if !mainlandPublished(row.Product) {
		return nil, ErrNotFound
	}
	allowed := map[string]bool{}
	for _, b := range s.bindings {
		if b.ProductID == id {
			if !b.product(row) {
				return nil, ErrNotFound
			}
			allowed[b.VariantID] = true
		}
	}
	// Compute visibility, buyer limits and product-wide sales limits before
	// narrowing variants. Filtering raw variants first miscounts sale limits.
	view, err := s.service.ProductForBuyer(ctx, token, user, id)
	if err != nil {
		return nil, err
	}
	variants, ok := view["variants"].([]map[string]any)
	if !ok {
		return nil, ErrUnavailable
	}
	filtered := []map[string]any{}
	var minPrice, maxPrice, stock, inventory, available int64
	minPrice = -1
	unlimited, tradable := false, false
	defaultID, _ := view["default_variant_id"].(string)
	for _, v := range variants {
		id, _ := v["id"].(string)
		if !allowed[id] {
			continue
		}
		filtered = append(filtered, v)
		price := v["price_quota"].(int64)
		if minPrice < 0 || price < minPrice {
			minPrice = price
		}
		if price > maxPrice {
			maxPrice = price
		}
		tradable = tradable || v["trading_paused"] == false
		unlimited = unlimited || v["unlimited_supply"] == true
		inventory += v["inventory_total"].(int64)
		if n := v["inventory_available"].(int64); n > 0 {
			stock += n
		}
		if n := v["sale_available"].(int64); n < 0 {
			available = -1
		} else if available >= 0 {
			available += n
		}
	}
	if len(filtered) == 0 {
		return nil, ErrNotFound
	}
	defaultPresent := false
	for _, v := range filtered {
		defaultPresent = defaultPresent || v["id"] == defaultID
	}
	if !defaultPresent {
		defaultID = filtered[0]["id"].(string)
	}
	for _, v := range filtered {
		v["is_default"] = v["id"] == defaultID
		if v["is_default"] == true {
			view["price_quota"] = v["price_quota"]
		}
	}
	if bound := view["sale_available"].(int64); bound >= 0 && (available < 0 || available > bound) {
		available = bound
	}
	view["variants"], view["default_variant_id"] = filtered, defaultID
	view["price_min_quota"], view["price_max_quota"] = minPrice, maxPrice
	view["inventory_total"], view["inventory_available"], view["available_stock"] = inventory, stock, stock
	view["unlimited_supply"], view["sale_available"] = unlimited, available
	view["trading_paused"] = view["trading_paused"] == true || !tradable
	if view["trading_paused"] == true {
		view["payment_methods"] = []string{}
	}
	return view, nil
}

type ssmcpStoreOrderIndex interface {
	ListSSMCPStoreOrdersPage(context.Context, Account, []SSMCPStoreSKU, int, int) ([]LocatedOrder, int64, error)
}

func mainlandPublished(p Product) bool {
	m := p.Legacy
	return m != nil && !m.TestMode && effectiveVisibility(m.Visibility, false) == "public" && p.Published && m.Approved && m.Status == "published"
}

// Bind the policy to this request only. For installed relay packs, both
// product approval and the installation's exact SKU binding are required.
// Old bindings authorize only the original buyer's order operations.
func (s *SSMCPStore) forPolicy(p mainlandPolicy) *SSMCPStore {
	current := &SSMCPStore{service: s.service, wallet: p.Wallet, orders: slices.Clone(s.bindings)}
	reviewed := map[string]bool{}
	for _, b := range s.bindings {
		reviewed[b.ProductID] = true
	}
	for _, b := range p.Active {
		if !reviewed[b.ProductID] || slices.Contains(s.bindings, b) {
			current.bindings = append(current.bindings, b)
		}
	}
	for _, group := range [][]SSMCPStoreSKU{p.Active, p.History} {
		for _, b := range group {
			if !reviewed[b.ProductID] {
				current.orders = append(current.orders, b)
			}
		}
	}
	return current
}

// Pickup stays buyer-only here even when a full-store listing allowed
// anonymous collection. The frozen order can outlive the active selection.
func (s *SSMCPStore) checkPickupOrder(ctx context.Context, token string, actor Account, id string) error {
	row, err := s.buyerOrder(ctx, token, actor, id)
	if err != nil {
		return err
	}
	o := row.Order
	if o.Legacy == nil || !slices.Contains(s.orders, SSMCPStoreSKU{
		ProductID: o.Legacy.ProductID, ShopID: row.ShopID, VariantID: o.VariantID,
		SellerKind: o.Seller.Kind, SellerID: o.Seller.ID,
	}) {
		return ErrForbidden
	}
	if (o.State != Paid && o.State != Fulfilled && o.State != SettlementPending && o.State != Settled) || o.RefundState == "requested" {
		return ErrConflict
	}
	return nil
}

func (s *SSMCPStore) claim(ctx context.Context, token string, actor Account, r LegacyRequest) (any, error) {
	var in struct {
		Code string `json:"pickup_code"`
	}
	collect := r.Action == "claim"
	if collect && legacyDecode(r.Body, &in) != nil {
		return nil, ErrInvalid
	}
	canonical, err := s.service.canonicalPickupToken(ctx, r.ID)
	if err != nil {
		return nil, err
	}
	id, suffix, ok := strings.Cut(canonical, ".")
	if !ok || len(id) != 64 || len(suffix) != 64 {
		return nil, ErrNotFound
	}
	if _, err := hex.DecodeString(id + suffix); err != nil {
		return nil, ErrNotFound
	}
	if err := s.checkPickupOrder(ctx, token, actor, id); err != nil {
		return nil, err
	}
	value, err := s.service.Pickup(ctx, token, actor.ID, canonical, in.Code, collect)
	if err != nil {
		return nil, err
	}
	if value["order_id"] != id {
		return nil, ErrConflict
	}
	if !collect {
		value["pickup_login_required"] = true
		value["pickup_login_satisfied"] = true
	}
	return value, nil
}

// Only explicitly approved public catalogue reads can omit authentication.
func (s *SSMCPStore) Execute(ctx context.Context, token string, actor Account, r LegacyRequest) (any, error) {
	if s == nil || s.service == nil {
		return nil, ErrUnavailable
	}
	anonymous := actor == (Account{}) && token == "" && (r.Action == "catalogue" || r.Action == "product")
	if !anonymous {
		if actor.Kind != "personal" || !actor.Valid() {
			return nil, ErrForbidden
		}
		if _, err := s.service.check(ctx, token, actor, Read); err != nil {
			return nil, err
		}
	}
	policy, err := s.service.mainlandPolicy(ctx)
	if err != nil {
		return nil, err
	}
	s = s.forPolicy(policy)
	switch r.Action {
	case "config":
		full, err := s.service.PublicConfig(ctx)
		if err != nil {
			return nil, err
		}
		view := map[string]any{"store_catalogue_supported": true, "store_access_supported": false, "store_checkout_recovery_supported": true, "store_collections_supported": false, "store_likes_supported": false}
		for _, key := range []string{"credits_per_usd", "minimum_unit_price_quota", "disclaimer_version", "disclaimer_text", "store_terms_supported", "store_pickup_mail_supported", "product_purchase_limits_supported"} {
			view[key] = full[key]
		}
		return view, nil
	case "disclaimer":
		return s.service.PublicDisclaimer(ctx, actor.ID)
	case "product":
		return s.product(ctx, token, actor.ID, r.ID)
	case "product_terms":
		if _, err := s.product(ctx, token, actor.ID, r.ID); err != nil {
			return nil, err
		}
		return s.service.PublicProductTerms(ctx, actor.ID, r.ID)
	case "catalogue":
		if r.Offset < 0 || r.Offset > 100000 || !Page(r.Limit) {
			return nil, ErrInvalid
		}
		seen := map[string]bool{}
		items := []map[string]any{}
		if s.wallet {
			items = append(items, walletTopupProduct())
		}
		for _, b := range s.bindings {
			if seen[b.ProductID] {
				continue
			}
			seen[b.ProductID] = true
			view, err := s.product(ctx, token, actor.ID, b.ProductID)
			if errors.Is(err, ErrNotFound) {
				continue
			}
			if err != nil {
				return nil, err
			}
			items = append(items, view)
		}
		total := len(items)
		start := min(r.Offset, total)
		end := min(start+r.Limit, total)
		return map[string]any{"items": items[start:end], "offset": r.Offset, "limit": r.Limit, "total": total, "has_more": end < total, "seller": nil}, nil
	case "my_orders":
		if r.Role != "" && r.Role != "buyer" || r.Offset < 0 || r.Offset > 100000 || !Page(r.Limit) {
			return nil, ErrInvalid
		}
		if len(s.orders) == 0 {
			return map[string]any{"items": []map[string]any{}, "total": int64(0), "offset": r.Offset, "limit": r.Limit, "has_more": false}, nil
		}
		index, ok := s.service.repo.(ssmcpStoreOrderIndex)
		if !ok {
			return nil, ErrUnavailable
		}
		rows, total, err := index.ListSSMCPStoreOrdersPage(ctx, actor, s.orders, r.Offset, r.Limit)
		if err != nil {
			return nil, err
		}
		items := []map[string]any{}
		for _, row := range rows {
			if row.Order.Buyer != actor || !s.permitsOrder(row.ShopID, row.Order) {
				return nil, ErrForbidden
			}
			view, err := legacyOrderView(row)
			if err != nil {
				return nil, err
			}
			items = append(items, view)
		}
		return map[string]any{"items": items, "total": total, "offset": r.Offset, "limit": r.Limit, "has_more": int64(r.Offset)+int64(len(items)) < total}, nil
	case "by_request_key":
		row, err := s.service.buyerOrderByRequestKey(ctx, token, actor, r.ID)
		if err != nil {
			return nil, err
		}
		if !s.permitsOrder(row.ShopID, row.Order) {
			return nil, ErrForbidden
		}
		return legacyOrderView(row)
	case "create_order":
		var in legacyCheckout
		if legacyDecode(r.Body, &in) != nil || !Key(in.RequestKey) || !Key(in.VariantID) || in.Quantity < 1 {
			return nil, ErrInvalid
		}
		binding, active := s.binding(in.ProductID, in.VariantID)
		// Recover the original order before checking mutable listing state.
		prior, err := s.buyerOrder(ctx, token, actor, ID("order", actor, actor.ID, in.RequestKey))
		if errors.Is(err, ErrNotFound) {
			if !active {
				return nil, ErrForbidden
			}
			row, locateErr := s.service.LocateProduct(ctx, in.ProductID)
			if locateErr != nil {
				return nil, locateErr
			}
			if !mainlandPublished(row.Product) {
				return nil, ErrNotFound
			}
			if !binding.product(row) {
				return nil, ErrForbidden
			}
		} else if err != nil {
			return nil, err
		} else if !active {
			// A lost creation response can outlive the selection. Match the
			// frozen SKU before Legacy checks the original checkout details.
			o := prior.Order
			binding = SSMCPStoreSKU{ProductID: in.ProductID, ShopID: prior.ShopID, VariantID: in.VariantID,
				SellerKind: o.Seller.Kind, SellerID: o.Seller.ID}
			if o.Legacy == nil || in.ProductID != o.Legacy.ProductID || in.VariantID != o.VariantID || !slices.Contains(s.orders, binding) {
				return nil, ErrForbidden
			}
		}
		r.ssmcpSKU = &binding
	case "claim_metadata", "claim":
		return s.claim(ctx, token, actor, r)
	case "pickup_link":
		if err := s.checkPickupOrder(ctx, token, actor, r.ID); err != nil {
			return nil, err
		}
		return s.service.legacyPickupLink(ctx, token, actor, r.ID)
	case "get_order", "pay_order", "cancel_order", "reconcile_order", "refunds", "request_refund", "cancel_refund":
		if _, err := s.buyerOrder(ctx, token, actor, r.ID); err != nil {
			return nil, err
		}
	case "payment_settings", "accept_disclaimer":
	default:
		return nil, ErrForbidden
	}
	return s.service.Legacy(ctx, token, actor, r)
}

// Share the policy lock with the admin writer until the order commits. A
// checkout read that raced with a completed removal cannot create a new order.
func (t *postgresTx) CheckMainlandSKU(b SSMCPStoreSKU) error {
	_, err := t.lockedStorePrice(func(tx Tx) (int64, error) { return 0, checkMainlandSKU(tx, b) })
	return err
}
func checkMainlandSKU(tx Tx, b SSMCPStoreSKU) error {
	policy, err := readMainlandPolicy(tx)
	if err != nil {
		return err
	}
	if !slices.Contains(policy.Active, b) {
		return ErrForbidden
	}
	return nil
}
