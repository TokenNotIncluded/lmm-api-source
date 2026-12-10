package store

import (
	"context"
	"database/sql"
	"encoding/json"
	"time"
)

const listingFloorSQL = `COALESCE((price_policy.body->>'minimum_unit_price_quota')::bigint,500000)`
const paidStoreOrderSQL = `COALESCE(o.body->>'payment_ref','')<>'' OR o.body->>'state' IN ('paid','fulfilled','settled','refund_pending','refunded')`
const legacyProductSelect = `SELECT p.shop_id,s.body,p.body,` + listingFloorSQL + `,COALESCE((SELECT jsonb_agg(v.body ORDER BY v.id) FROM lmm_store.variants v WHERE v.shop_id=p.shop_id AND v.body->>'product_id'=p.id),'[]'::jsonb), (SELECT jsonb_build_object('paid_quantity',COALESCE(SUM(CASE WHEN ` + paidStoreOrderSQL + ` THEN (o.body->>'quantity')::bigint ELSE 0 END),0),'reserved_quantity',COALESCE(SUM(CASE WHEN o.body->>'state' IN ('awaiting_payment','payment_pending') AND COALESCE(o.body->>'payment_ref','')='' THEN (o.body->>'quantity')::bigint ELSE 0 END),0),'net_paid_quantity',COALESCE(SUM(CASE WHEN o.body->>'state' IN ('paid','fulfilled','settled') THEN (o.body->>'quantity')::bigint ELSE 0 END),0)) FROM lmm_store.orders o JOIN lmm_store.variants ov ON ov.shop_id=o.shop_id AND ov.id=o.body->>'variant_id' WHERE o.shop_id=p.shop_id AND ov.body->>'product_id'=p.id) FROM lmm_store.products p JOIN lmm_store.shops s ON s.shop_id=p.shop_id AND s.id=p.shop_id LEFT JOIN lmm_store.commands price_policy ON price_policy.shop_id='` + pricePolicyScope + `' AND price_policy.id='` + pricePolicyKey + `' `

func (p *Postgres) productRows(ctx context.Context, query string, args ...any) ([]LocatedProduct, error) {
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	rows, err := p.db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := []LocatedProduct{}
	for rows.Next() {
		var v LocatedProduct
		var shop, product, variants, stats []byte
		if err = rows.Scan(&v.ShopID, &shop, &product, &v.minimumUnitPrice, &variants, &stats); err != nil {
			return nil, err
		}
		var s Shop
		if json.Unmarshal(shop, &s) != nil || json.Unmarshal(product, &v.Product) != nil || json.Unmarshal(variants, &v.Variants) != nil || json.Unmarshal(stats, &v.Stats) != nil {
			return nil, ErrUnavailable
		}
		v.Owner = s.Owner
		out = append(out, v)
	}
	return out, rows.Err()
}
func (p *Postgres) FindProduct(ctx context.Context, id string) (LocatedProduct, error) {
	if !Text(id, 128) {
		return LocatedProduct{}, ErrInvalid
	}
	rows, err := p.productRows(ctx, legacyProductSelect+`WHERE p.id=$1 LIMIT 2`, id)
	if err != nil {
		return LocatedProduct{}, err
	}
	return onlyOne(rows)
}
func (p *Postgres) FindOrder(ctx context.Context, id string) (LocatedOrder, error) {
	if !Text(id, 128) {
		return LocatedOrder{}, ErrInvalid
	}
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	rows, err := p.db.QueryContext(ctx, `SELECT o.shop_id,o.body,COALESCE(v.body->>'product_id','') FROM lmm_store.orders o LEFT JOIN lmm_store.variants v ON v.shop_id=o.shop_id AND v.id=o.body->>'variant_id' WHERE o.id=$1 LIMIT 2`, id)
	if err != nil {
		return LocatedOrder{}, err
	}
	defer rows.Close()
	var found []LocatedOrder
	for rows.Next() {
		var v LocatedOrder
		var body []byte
		if err = rows.Scan(&v.ShopID, &body, &v.ProductID); err != nil {
			return v, err
		}
		if err = json.Unmarshal(body, &v.Order); err != nil {
			return v, err
		}
		found = append(found, v)
	}
	if err = rows.Err(); err != nil {
		return LocatedOrder{}, err
	}
	return onlyOne(found)
}
func (p *Postgres) ListPublished(ctx context.Context, seller int64, query string, offset, limit int) ([]LocatedProduct, error) {
	return p.ListPublishedQuery(ctx, CatalogueQuery{Seller: seller, Text: query, Offset: offset, Limit: limit, Sort: "comprehensive"})
}
func (p *Postgres) ListPublishedQuery(ctx context.Context, q CatalogueQuery) ([]LocatedProduct, error) {
	// All ordering fragments are constants chosen from an allowlist. User text is
	// a parameter and matched literally, including percent/underscore/backslash.
	created := `COALESCE(p.body->'legacy'->>'created_at',p.body->'legacy_public'->>'created_at','0')::bigint`
	sales := `COALESCE((SELECT SUM((o.body->>'quantity')::bigint) FROM lmm_store.orders o JOIN lmm_store.variants ov ON ov.shop_id=o.shop_id AND ov.id=o.body->>'variant_id' WHERE o.shop_id=p.shop_id AND ov.body->>'product_id'=p.id AND o.body->>'state' IN ('paid','fulfilled','settled') AND COALESCE(o.body->'total'->>'amount_credits',o.body->'total'->>'amount_minor','0')::numeric>0),0)`
	tradable := `($11::boolean AND COALESCE(jsonb_typeof(p.body->'legacy')='object',false) AND COALESCE(p.body->'legacy'->>'status',p.body->'legacy_public'->>'status','published')='published' AND NOT COALESCE((p.body->'legacy'->>'test_mode')::boolean,false) AND COALESCE((p.body->'legacy'->>'approved')::boolean,true) AND (p.body->'legacy'->>'sale_limit' IS NULL OR (p.body->'legacy'->>'sale_limit')::bigint>COALESCE((SELECT SUM((qv.body->>'claimed')::bigint) FROM lmm_store.variants qv WHERE qv.shop_id=p.shop_id AND qv.body->>'product_id'=p.id),0)) AND EXISTS (SELECT 1 FROM lmm_store.variants av WHERE av.shop_id=p.shop_id AND av.body->>'product_id'=p.id AND COALESCE((av.body->'legacy'->>'enabled')::boolean,true) AND (av.body->'price'->>'amount_credits')::bigint >= GREATEST(1,` + listingFloorSQL + `) AND (NOT COALESCE((av.body->>'track_stock')::boolean,false) OR COALESCE((av.body->>'stock')::bigint,0)>COALESCE((av.body->>'reserved')::bigint,0)) AND (COALESCE((av.body->>'quota')::bigint,0)<0 OR COALESCE((av.body->>'quota')::bigint,0)>COALESCE((av.body->>'claimed')::bigint,0))))`
	order := created + ` DESC,p.id ASC`
	switch q.Sort {
	case "", "comprehensive":
		order = `CASE WHEN ` + tradable + ` THEN 0 ELSE 1 END,(` + sales + `::numeric*86400+` + created + `) DESC,p.id ASC`
	case "sales":
		order = sales + ` DESC,` + order
	case "newest":
	default:
		return nil, ErrInvalid
	}
	var auto, ai, guest any
	if q.AutoDelivery != nil {
		auto = *q.AutoDelivery
	}
	if q.AIProcessing != nil {
		ai = *q.AIProcessing
	}
	if q.GuestPurchase != nil {
		guest = *q.GuestPurchase
	}
	metadata := `(CASE WHEN jsonb_typeof(p.body->'legacy')='object' THEN p.body->'legacy' ELSE p.body->'legacy_public' END)`
	visibility := `COALESCE(NULLIF(` + metadata + `->>'visibility',''),CASE WHEN COALESCE((` + metadata + `->>'test_mode')::boolean,false) THEN 'private' ELSE 'public' END)`
	published := `((p.body->>'published')::boolean AND (NULLIF(p.body->'legacy','null'::jsonb) IS NULL OR (COALESCE((p.body->'legacy'->>'approved')::boolean,false) AND p.body->'legacy'->>'status'='published')))`
	audience := `((` + published + ` AND (` + visibility + `='public' OR ($12::bigint>0 AND ` + visibility + `='registered'))) OR ($12::bigint>0 AND ` + visibility + `='private' AND (s.body->'owner'->>'id')::bigint=$12 AND COALESCE(p.body->'legacy'->>'status',p.body->'legacy_public'->>'status','published') IN ('draft','pending','published')))`
	where := `WHERE ` + audience + ` AND s.body->'owner'->>'kind'='personal' AND ($1::bigint=0 OR (s.body->'owner'->>'id')::bigint=$1) AND ($2='' OR position(lower($2) in lower(COALESCE(p.body->>'title','')||' '||COALESCE(p.body->'legacy'->>'description',p.body->'legacy_public'->>'description','')))>0) AND ($5='' OR COALESCE(p.body->'legacy_public'->'display_tags','[]'::jsonb) ? $5) AND ($6::boolean IS NULL OR COALESCE((p.body->'legacy_public'->'catalogue'->>'auto_delivery')::boolean,false)=$6) AND ($7::boolean IS NULL OR COALESCE((p.body->'legacy_public'->'catalogue'->>'ai_processing')::boolean,false)=$7) AND ($8::boolean IS NULL OR NOT COALESCE((p.body->'legacy'->>'purchase_login_required')::boolean,(p.body->'legacy_public'->>'purchase_login_required')::boolean,true)=$8) AND ($9='' OR COALESCE(p.body->'legacy_public'->>'category_id','')=$9) AND ($10='' OR ` + tradable + `=($10='in_stock')) ORDER BY ` + order + ` OFFSET $3 LIMIT $4`
	return p.productRows(ctx, legacyProductSelect+where, q.Seller, q.Text, q.Offset, q.Limit, q.Tag, auto, ai, guest, q.CategoryID, q.Stock, q.FundsReady, q.viewerID)
}
func (p *Postgres) ListLegacyProducts(ctx context.Context, seller int64, reviews bool, offset, limit int) ([]LocatedProduct, error) {
	return p.productRows(ctx, legacyProductSelect+`WHERE s.body->'owner'->>'kind'='personal' AND (($2::boolean AND (COALESCE(p.body->'legacy'->>'status',p.body->'legacy_public'->>'status')='pending' OR EXISTS(SELECT 1 FROM jsonb_array_elements(COALESCE(p.body->'ai_review'->'jobs','[]'::jsonb)) j WHERE j->>'token'=p.body->'ai_review'->>'token' AND j->>'applied'='true'))) OR (NOT $2 AND (s.body->'owner'->>'id')::bigint=$1)) AND COALESCE(p.body->'legacy'->>'status','')<>'deleted' ORDER BY (COALESCE(p.body->'legacy'->>'status',p.body->'legacy_public'->>'status')='pending') DESC,COALESCE(p.body->'legacy'->>'created_at',p.body->'legacy_public'->>'created_at','0')::bigint DESC,p.id ASC OFFSET $3 LIMIT $4`, seller, reviews, offset, limit)
}
func (p *Postgres) ListLegacyOrders(ctx context.Context, actor Account, role string, offset, limit int) ([]LocatedOrder, error) {
	rows, _, err := p.ListLegacyOrdersPage(ctx, actor, role, offset, limit)
	return rows, err
}

// Count and page share one statement snapshot, including pages beyond the end.
// The LEFT JOIN anchor yields exactly one NULL row only for an empty page.
func (p *Postgres) ListLegacyOrdersPage(ctx context.Context, actor Account, role string, offset, limit int) ([]LocatedOrder, int64, error) {
	if !actor.Valid() || role != "buyer" && role != "seller" || offset < 0 || offset > 100000 || !Page(limit) {
		return nil, 0, ErrInvalid
	}
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	rows, err := p.db.QueryContext(ctx, `WITH matched AS (
 SELECT o.id,o.shop_id,o.body,COALESCE(o.body->'legacy'->>'product_id',v.body->>'product_id','') AS product_id
 FROM lmm_store.orders o LEFT JOIN lmm_store.variants v ON v.shop_id=o.shop_id AND v.id=o.body->>'variant_id'
 WHERE o.body->($1::text)->>'kind'=$2 AND (o.body->($1::text)->>'id')::bigint=$3
), page AS (SELECT * FROM matched ORDER BY id,shop_id OFFSET $4 LIMIT $5)
 SELECT page.shop_id,page.body,page.product_id,(SELECT COUNT(*) FROM matched)
 FROM (SELECT 1) anchor LEFT JOIN page ON true ORDER BY page.id,page.shop_id`, role, actor.Kind, actor.ID, offset, limit)
	if err != nil {
		return nil, 0, err
	}
	defer rows.Close()
	out := []LocatedOrder{}
	var total int64
	for rows.Next() {
		var shopID, productID sql.NullString
		var raw []byte
		if err = rows.Scan(&shopID, &raw, &productID, &total); err != nil {
			return nil, 0, err
		}
		if !shopID.Valid { // SQL anchor, never a persisted order.
			continue
		}
		v := LocatedOrder{ShopID: shopID.String, ProductID: productID.String}
		if json.Unmarshal(raw, &v.Order) != nil {
			return nil, 0, ErrUnavailable
		}
		out = append(out, v)
	}
	return out, total, rows.Err()
}

func (p *Postgres) PendingDeliveries(ctx context.Context, after string, limit int) ([]LocatedOrder, error) {
	if !Page(limit) {
		return nil, ErrInvalid
	}
	ctx, cancel := context.WithTimeout(ctx, 3*time.Second)
	defer cancel()
	rows, err := p.db.QueryContext(ctx, `SELECT shop_id,body FROM lmm_store.orders WHERE id>$1 AND (body->'legacy'->>'delivery_template'='fixed-content' OR jsonb_array_length(COALESCE(body->'stock_items','[]'::jsonb))>0) AND body->>'state' IN ('payment_pending','paid','fulfilled','settlement_pending') AND COALESCE(body->>'refund_state','')<>'requested' ORDER BY id LIMIT $2`, after, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := []LocatedOrder{}
	for rows.Next() {
		var row LocatedOrder
		var raw []byte
		if err = rows.Scan(&row.ShopID, &raw); err != nil {
			return nil, err
		}
		if json.Unmarshal(raw, &row.Order) != nil {
			return nil, ErrUnavailable
		}
		if row.Order.Legacy != nil {
			row.ProductID = row.Order.Legacy.ProductID
		}
		out = append(out, row)
	}
	return out, rows.Err()
}

func (t *postgresTx) paidProductQuantity(product string) (int64, error) {
	var paid int64
	err := t.tx.QueryRowContext(t.ctx, `SELECT COALESCE(SUM((o.body->>'quantity')::bigint),0)
		FROM lmm_store.orders o JOIN lmm_store.variants v ON v.shop_id=o.shop_id AND v.id=o.body->>'variant_id'
		WHERE o.shop_id=$1 AND v.body->>'product_id'=$2 AND (`+paidStoreOrderSQL+`)`, t.shop, product).Scan(&paid)
	return paid, err
}

// Scope before counting/paging; filtering a generic buyer page can hide rows
// and expose totals for unrelated purchases. Only extension-owned data is read.
func (p *Postgres) ListSSMCPStoreOrdersPage(ctx context.Context, actor Account, bindings []SSMCPStoreSKU, offset, limit int) ([]LocatedOrder, int64, error) {
	if actor.Kind != "personal" || !actor.Valid() || offset < 0 || offset > 100000 || !Page(limit) || len(bindings) == 0 || validateMainlandBindings(bindings) != nil {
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
