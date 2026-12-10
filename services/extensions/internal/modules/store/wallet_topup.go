// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"strings"
)

const walletTopupID = "wallet-topup"
const walletTopupTitle = "Wallet top-up"

// The official product has no merchant balance, stored price or delivery
// inventory. Core quotes the exact charge and credit for the chosen channel.
func walletTopupProduct() map[string]any {
	return map[string]any{
		"id": walletTopupID, "record_kind": "wallet_topup", "title": walletTopupTitle,
		"description": "Add funds to your wallet using an external payment method.",
		"official":    true, "seller_id": int64(0), "status": "published", "visibility": "public",
		"purchase_login_required": true, "max_quantity_per_order": int64(1),
		"image_urls": []string{}, "links": []any{}, "payment_methods": []string{},
		"price_quota": nil, "unlimited_supply": true, "available_stock": -1, "sale_available": -1,
		"display_tags": []string{"auto_delivery"}, "promotion_expires_at": 0,
		"catalogue":          map[string]any{"auto_delivery": true, "ai_processing": false, "custom_tags": []string{}},
		"default_variant_id": walletTopupID,
		"variants": []map[string]any{{
			"id": walletTopupID, "product_id": walletTopupID, "name": walletTopupTitle,
			"price_quota": nil, "enabled": true, "is_default": true, "unlimited_supply": true,
			"inventory_total": 0, "inventory_available": -1, "reserved_stock": 0, "sale_available": -1,
			"trading_paused": false, "created_at": nil, "updated_at": nil,
		}},
		"created_at": nil, "updated_at": nil, "review_note": "",
	}
}

func matchesWalletTopup(q CatalogueQuery) bool {
	if q.Seller != 0 || q.CategoryID != "" || q.Tag != "" || q.Stock == "out_of_stock" ||
		q.AutoDelivery != nil && !*q.AutoDelivery || q.AIProcessing != nil && *q.AIProcessing ||
		q.GuestPurchase != nil && *q.GuestPurchase {
		return false
	}
	needle := strings.ToLower(strings.TrimSpace(q.Text))
	for _, term := range []string{
		walletTopupTitle, walletTopupID, "top up", "topup", "add funds", "recharge", "wallet balance",
		"站内余额充值", "钱包充值", "站內餘額儲值", "錢包充值", "ウォレットにチャージ",
		"Recharger le portefeuille", "Пополнение кошелька", "Nạp tiền vào ví",
	} {
		if strings.Contains(strings.ToLower(term), needle) {
			return true
		}
	}
	return false
}

func (s *Service) catalogueWithWalletTopup(ctx context.Context, q CatalogueQuery) ([]map[string]any, error) {
	// The built-in item occupies one place across the whole catalogue. It
	// has no merchant sales count or listing date, so rank it last on those sorts.
	if q.Sort == "comprehensive" {
		if q.Offset > 0 {
			q.Offset--
			return s.merchantCatalogue(ctx, q)
		}
		items := []map[string]any{walletTopupProduct()}
		if q.Limit == 1 {
			return items, nil
		}
		q.Limit--
		rest, err := s.merchantCatalogue(ctx, q)
		if err != nil {
			return nil, err
		}
		return append(items, rest...), nil
	}
	items, err := s.merchantCatalogue(ctx, q)
	if err != nil || len(items) == q.Limit {
		return items, err
	}
	if len(items) == 0 && q.Offset > 0 {
		// An empty page immediately after the last merchant item can contain
		// the top-up. Later, out-of-range offsets must remain empty.
		q.Offset--
		q.Limit = 1
		previous, err := s.merchantCatalogue(ctx, q)
		if err != nil || len(previous) == 0 {
			return items, err
		}
	}
	return append(items, walletTopupProduct()), nil
}
