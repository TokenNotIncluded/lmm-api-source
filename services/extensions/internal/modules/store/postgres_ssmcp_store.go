// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"context"
	"database/sql"
	"encoding/json"
	"time"
)

// Scope before counting/paging; filtering a generic buyer page can hide rows
// and expose totals for unrelated purchases. Only extension-owned data is read.
func (p *Postgres) ListSSMCPStoreOrdersPage(ctx context.Context, actor Account, bindings []SSMCPStoreSKU, offset, limit int) ([]LocatedOrder, int64, error) {
	if actor.Kind != "personal" || !actor.Valid() || offset < 0 || offset > 100000 || !Page(limit) || len(bindings) == 0 || ValidateSSMCPStoreSKUs(bindings) != nil {
		return nil, 0, ErrInvalid
	}
	raw, err := json.Marshal(bindings)
	if err != nil {
		return nil, 0, ErrInvalid
	}
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	rows, err := p.db.QueryContext(ctx, `WITH allowed AS (
 SELECT * FROM jsonb_to_recordset($4::jsonb) AS b(shop_id text, variant_id text, seller_kind text, seller_id bigint)
), matched AS (
 SELECT o.id,o.shop_id,o.body,COALESCE(o.body->'legacy'->>'product_id',v.body->>'product_id','') AS product_id
 FROM lmm_store.orders o LEFT JOIN lmm_store.variants v ON v.shop_id=o.shop_id AND v.id=o.body->>'variant_id'
 WHERE o.body->'buyer'->>'kind'='personal' AND (o.body->'buyer'->>'id')::bigint=$1
 AND EXISTS(SELECT FROM allowed a WHERE a.shop_id=o.shop_id AND a.variant_id=o.body->>'variant_id'
   AND a.seller_kind=o.body->'seller'->>'kind' AND a.seller_id=(o.body->'seller'->>'id')::bigint)
), page AS (SELECT * FROM matched ORDER BY id,shop_id OFFSET $2 LIMIT $3)
 SELECT page.shop_id,page.body,page.product_id,(SELECT COUNT(*) FROM matched)
 FROM (SELECT 1) anchor LEFT JOIN page ON true ORDER BY page.id,page.shop_id`, actor.ID, offset, limit, string(raw))
	if err != nil {
		return nil, 0, err
	}
	defer rows.Close()
	out := []LocatedOrder{}
	var total int64
	for rows.Next() {
		var shop, product sql.NullString
		var body []byte
		if err := rows.Scan(&shop, &body, &product, &total); err != nil {
			return nil, 0, err
		}
		if !shop.Valid {
			continue
		}
		row := LocatedOrder{ShopID: shop.String, ProductID: product.String}
		if json.Unmarshal(body, &row.Order) != nil {
			return nil, 0, ErrUnavailable
		}
		out = append(out, row)
	}
	return out, total, rows.Err()
}
