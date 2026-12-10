// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package store

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"net/url"
	"time"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/marketreview"
)

type CatalogueQuery struct {
	Seller                                    int64
	Text, Sort, CategoryID, Tag, Stock        string
	Offset, Limit                             int
	AutoDelivery, AIProcessing, GuestPurchase *bool
	FundsReady                                bool
	// Only the Store frontend supports Core-quoted products. Merchant-only
	// consumers such as the assistant require a fixed product price.
	IncludeWalletTopup bool
	viewerID           int64
}
type LegacyRequest struct {
	ssmcpSKU            *SSMCPStoreSKU
	Action, ID, ChildID string
	StockID, Days       string
	Body                json.RawMessage
	Offset, Limit       int
	Role                string
}
type LegacyLink struct {
	Title       string `json:"title"`
	URL         string `json:"url"`
	Description string `json:"description"`
}

// Only public seller input belongs here. Delivery material remains private in
// the variant and is never copied into the reviewed public snapshot.
type LegacyProductMetadata struct {
	CategoryID            string       `json:"category_id,omitempty"`
	Description           string       `json:"description"`
	ImageURLs             []string     `json:"image_urls"`
	Contact               string       `json:"contact"`
	Links                 []LegacyLink `json:"links"`
	TestMode              bool         `json:"test_mode"`
	Visibility            string       `json:"visibility"`
	PurchaseLoginRequired bool         `json:"purchase_login_required"`
	MaxQuantityPerOrder   *int64       `json:"max_quantity_per_order"`
	MaxQuantityPerBuyer   *int64       `json:"max_quantity_per_buyer"`
	Template              string       `json:"template"`
	DeliveryStrategy      string       `json:"delivery_strategy"`
	PaymentMethods        []string     `json:"payment_methods"`
	PickupLoginRequired   bool         `json:"pickup_login_required"`
	PickupCodeRequired    bool         `json:"pickup_code_required"`
	EmailPickupLink       bool         `json:"email_pickup_link"`
	Status                string       `json:"status"`
	ReviewNote            string       `json:"review_note"`
	ReviewedBy            int64        `json:"reviewed_by"`
	ReviewedAt            int64        `json:"reviewed_at"`
	Approved              bool         `json:"approved"`
	CreatedAt             int64        `json:"created_at"`
	UpdatedAt             int64        `json:"updated_at"`
	DefaultVariantID      string       `json:"default_variant_id"`
	SaleLimit             *int64       `json:"sale_limit"`
}
type LegacyVariantMetadata struct {
	Template     string `json:"template"`
	Enabled      bool   `json:"enabled"`
	FixedContent string `json:"fixed_content,omitempty"`
	CreatedAt    int64  `json:"created_at"`
	UpdatedAt    int64  `json:"updated_at"`
}
type LegacyVariantInput struct {
	Name         string  `json:"name"`
	PriceQuota   int64   `json:"price_quota"`
	Template     string  `json:"template"`
	Enabled      bool    `json:"enabled"`
	FixedContent *string `json:"fixed_content,omitempty"`
}
type LegacyProductInput struct {
	Variants              []LegacyVariantInput `json:"variants,omitempty"`
	CategoryID            *string              `json:"category_id,omitempty"`
	Title                 string               `json:"title"`
	Description           string               `json:"description"`
	ImageURLs             []string             `json:"image_urls"`
	Contact               string               `json:"contact"`
	Links                 []LegacyLink         `json:"links"`
	PriceQuota            int64                `json:"price_quota"`
	TestMode              *bool                `json:"test_mode,omitempty"`
	Visibility            *string              `json:"visibility,omitempty"`
	PurchaseLoginRequired *bool                `json:"purchase_login_required,omitempty"`
	MaxQuantityPerOrder   *int64               `json:"max_quantity_per_order,omitempty"`
	MaxQuantityPerBuyer   *int64               `json:"max_quantity_per_buyer,omitempty"`
	Template              string               `json:"template"`
	FixedContent          *string              `json:"fixed_content,omitempty"`
	DeliveryStrategy      string               `json:"delivery_strategy"`
	PaymentMethods        []string             `json:"payment_methods"`
	PickupLoginRequired   bool                 `json:"pickup_login_required"`
	PickupCodeRequired    bool                 `json:"pickup_code_required"`
	EmailPickupLink       bool                 `json:"email_pickup_link"`
}
type administrativeAuthority interface {
	CheckAdmin(context.Context, string, bool) (int64, error)
}
type legacyReadIndex interface {
	ListLegacyProducts(context.Context, int64, bool, int, int) ([]LocatedProduct, error)
	ListLegacyOrders(context.Context, Account, string, int, int) ([]LocatedOrder, error)
	ListPublishedQuery(context.Context, CatalogueQuery) ([]LocatedProduct, error)
}

func legacyDecode(raw []byte, out any) error {
	if len(raw) == 0 || len(raw) > 512<<10 {
		return ErrInvalid
	}
	d := json.NewDecoder(bytes.NewReader(raw))
	d.DisallowUnknownFields()
	if d.Decode(out) != nil || d.Decode(new(any)) != io.EOF {
		return ErrInvalid
	}
	return nil
}
func legacyRandomID() (string, error) {
	var b [16]byte
	if _, err := rand.Read(b[:]); err != nil {
		return "", err
	}
	b[6] = (b[6] & 15) | 64
	b[8] = (b[8] & 63) | 128
	s := hex.EncodeToString(b[:])
	return s[:8] + "-" + s[8:12] + "-" + s[12:16] + "-" + s[16:20] + "-" + s[20:], nil
}
func legacyPage(items any, count, offset, limit int) map[string]any {
	return map[string]any{"items": items, "offset": offset, "limit": limit, "has_more": count == limit}
}

// Config describes capabilities actually mounted by this service. It does not
// advertise external gateways, guest checkout, fees or unsupported read models.
func (s *Service) PublicConfig(ctx context.Context) (map[string]any, error) {
	if ctx == nil || ctx.Err() != nil {
		return nil, ErrUnavailable
	}
	var floor, relay int64
	var links productLinkPresets
	err := s.repo.Within(ctx, pricePolicyScope, func(tx Tx) error {
		var err error
		if floor, err = readMinimumUnitPrice(tx); err != nil {
			return err
		}
		if relay, err = readRelayPricePerGiB(tx); err != nil {
			return err
		}
		err = tx.Get("commands", productLinkPresetsKey, &links)
		if errors.Is(err, ErrNotFound) {
			links.Presets = []productLinkPreset{}
			return nil
		}
		return err
	})
	if err != nil {
		return nil, err
	}
	_, collectionsSupported := s.repo.(collectionRepository)
	return map[string]any{"fee_bps": 0, "seller_fee_configurable": false, "promotion_quota": 0, "paid_promotions_supported": false, "minimum_unit_price_quota": floor, "relay_price_quota_per_gib": relay, "credits_per_usd": int64(500000), "external_minimum_quota": int64(5000000), "product_test_mode_supported": true, "store_catalogue_supported": true, "store_collections_supported": collectionsSupported, "store_categories_supported": true, "store_likes_supported": true, "store_svg_media_supported": false, "extore_import_supported": false, "extore_redirect_uri": "", "store_merchant_home_supported": s.merchantHomeReady(), "store_access_supported": false, "store_checkout_recovery_supported": true, "store_visibility_supported": true, "store_self_purchase_supported": s.selfPurchaseAvailable(), "store_terms_supported": true, "store_pickup_mail_supported": s.PickupMailEnabled(), "store_random_delivery_supported": false, "product_purchase_limits_supported": true, "fixed_content_supported": true, "stock_items_supported": s.StockReady(), "product_variants_create_supported": true, "product_link_presets": links.Presets, "linuxdo_units_per_usd": "0", "disclaimer_version": "merchant-store-v1", "disclaimer_text": legacyDisclaimerText, "platform_payment_methods": []any{}, "platform_payment_catalog": []any{}}, nil
}

func (s *Service) PublicCatalogueQuery(ctx context.Context, q CatalogueQuery) ([]map[string]any, error) {
	q.viewerID = 0
	return s.catalogueQuery(ctx, q)
}

func (s *Service) CatalogueForViewer(ctx context.Context, token string, userID int64, q CatalogueQuery) ([]map[string]any, error) {
	if userID < 0 {
		return nil, ErrInvalid
	}
	if userID > 0 {
		if _, err := s.check(ctx, token, Account{Kind: "personal", ID: userID}, Read); err != nil {
			return nil, err
		}
	}
	q.viewerID = userID
	return s.catalogueQuery(ctx, q)
}

func (s *Service) catalogueQuery(ctx context.Context, q CatalogueQuery) ([]map[string]any, error) {
	if q.Seller < 0 || q.Seller > 2147483647 || len(q.Text) > 200 || q.Offset < 0 || q.Offset > 100000 || !Page(q.Limit) || len(q.Tag) > 512 || len(q.CategoryID) > 128 {
		return nil, ErrInvalid
	}
	if q.Sort == "" {
		q.Sort = "comprehensive"
	}
	if q.Sort != "comprehensive" && q.Sort != "sales" && q.Sort != "newest" {
		return nil, ErrInvalid
	}
	if q.Stock != "" && q.Stock != "in_stock" && q.Stock != "out_of_stock" {
		return nil, ErrInvalid
	}
	if q.CategoryID != "" && !categoryID(q.CategoryID) {
		return nil, ErrInvalid
	}
	if q.IncludeWalletTopup && matchesWalletTopup(q) {
		return s.catalogueWithWalletTopup(ctx, q)
	}
	return s.merchantCatalogue(ctx, q)
}

func (s *Service) merchantCatalogue(ctx context.Context, q CatalogueQuery) ([]map[string]any, error) {
	idx, ok := s.repo.(legacyReadIndex)
	if !ok {
		if q.viewerID == 0 && q.Sort == "comprehensive" && q.CategoryID == "" && q.Tag == "" && q.Stock == "" && q.AutoDelivery == nil && q.AIProcessing == nil && q.GuestPurchase == nil {
			return s.PublicCatalogue(ctx, q.Seller, q.Text, q.Offset, q.Limit)
		}
		return nil, ErrUnavailable
	}
	q.FundsReady = s.funds.Available()
	rows, err := idx.ListPublishedQuery(ctx, q)
	if err != nil {
		return nil, err
	}
	out := make([]map[string]any, 0, len(rows))
	for _, row := range rows {
		v, err := s.publicLegacyViewFor(row, true, q.viewerID)
		if err != nil {
			return nil, err
		}
		out = append(out, v)
	}
	return out, nil
}

func (s *Service) legacyShop(ctx context.Context, actor Account) (Shop, error) {
	id := ID("legacy-web-shop-v1", actor)
	var shop Shop
	err := s.repo.Within(ctx, id, func(tx Tx) error {
		err := tx.Get("shops", id, &shop)
		if err == nil {
			if shop.Owner != actor {
				return ErrConflict
			}
			return nil
		}
		if !errors.Is(err, ErrNotFound) {
			return err
		}
		shop = Shop{ID: id, Owner: actor, Title: "Merchant store"}
		return tx.Put("shops", id, shop)
	})
	return shop, err
}
func variantsFor(tx Tx, id string) ([]Variant, error) {
	var out []Variant
	after := ""
	for page := 0; page < 100; page++ {
		rows, err := tx.List("variants", after, 100)
		if err != nil {
			return nil, err
		}
		for _, b := range rows {
			var v Variant
			if json.Unmarshal(b, &v) != nil {
				return nil, ErrUnavailable
			}
			after = v.ID
			if v.ProductID == id {
				out = append(out, v)
			}
		}
		if len(rows) < 100 {
			return out, nil
		}
	}
	return nil, ErrUnavailable
}

func (s *Service) Legacy(ctx context.Context, token string, actor Account, r LegacyRequest) (any, error) {
	if actor.Kind != "personal" || !actor.Valid() {
		return nil, ErrForbidden
	}
	if _, err := s.check(ctx, token, actor, Manage); err != nil {
		return nil, err
	}
	switch r.Action {
	case "mainland_products", "save_mainland_products":
		return s.adminMainlandProducts(ctx, token, r)
	case "save_product_link_presets":
		return nil, s.saveProductLinkPresets(ctx, token, r.Body)
	case "set_minimum_price":
		return nil, s.setMinimumUnitPrice(ctx, token, r.Body)
	case "payment_settings":
		return s.paymentSettings(), nil
	case "my_home", "save_home":
		return s.legacyMerchantHome(ctx, actor, r)
	case "save_announcement":
		return s.saveStoreAnnouncement(ctx, token, r)
	case "stock_list", "stock_add", "stock_remove":
		return s.legacyStock(ctx, actor, r)
	case "cart", "favorites", "save_cart", "save_favorite", "delete_cart", "delete_favorite", "clear_cart", "clear_favorites", "cleanup_collections":
		return s.collections(ctx, actor, r)
	case "admin_categories", "save_category":
		return s.legacyCategories(ctx, token, r)
	case "product_category":
		return s.setProductCategory(ctx, actor, r)
	case "pickup_link":
		return s.legacyPickupLink(ctx, token, actor, r.ID)
	case "submit_product", "unlist_product", "delete_product", "cancel_order", "reconcile_order":
		if len(r.Body) > 0 {
			var empty map[string]any
			if legacyDecode(r.Body, &empty) != nil || empty == nil || len(empty) != 0 {
				return nil, ErrInvalid
			}
		}
	}
	switch r.Action {
	case "accept_disclaimer":
		return s.acceptLegacyDisclaimer(ctx, actor, r)
	case "my_terms", "save_terms":
		return s.legacyTerms(ctx, actor, r)
	case "my_products", "reviews":
		if r.Offset < 0 || r.Offset > 100000 || !Page(r.Limit) {
			return nil, ErrInvalid
		}
		reviews := r.Action == "reviews"
		if reviews {
			a, ok := s.auth.(administrativeAuthority)
			if !ok {
				return nil, ErrUnavailable
			}
			if _, err := a.CheckAdmin(ctx, token, false); err != nil {
				return nil, err
			}
		}
		idx, ok := s.repo.(legacyReadIndex)
		if !ok {
			return nil, ErrUnavailable
		}
		rows, err := idx.ListLegacyProducts(ctx, actor.ID, reviews, r.Offset, r.Limit)
		if err != nil {
			return nil, err
		}
		out := []map[string]any{}
		for _, row := range rows {
			v, err := s.merchantProductView(row, actor.ID)
			if err != nil {
				return nil, err
			}
			out = append(out, v)
		}
		return legacyPage(out, len(out), r.Offset, r.Limit), nil
	case "save_product":
		return s.saveLegacyProduct(ctx, token, actor, r)
	case "my_orders", "by_request_key", "create_order", "get_order", "pay_order", "reconcile_order", "cancel_order", "refunds", "request_refund", "decide_refund", "cancel_refund", "proactive_refund":
		return s.legacyOrder(ctx, token, actor, r)
	}
	row, err := s.LocateProduct(ctx, r.ID)
	if err != nil {
		return nil, err
	}
	reviewer := int64(0)
	if r.Action == "review_product" {
		a, ok := s.auth.(administrativeAuthority)
		if !ok {
			return nil, ErrUnavailable
		}
		reviewer, err = a.CheckAdmin(ctx, token, false)
		if err != nil {
			return nil, err
		}
	} else if row.Owner != actor {
		return nil, ErrForbidden
	}
	if row.Product.Legacy == nil {
		return nil, ErrUnavailable
	}
	if row.Product.Legacy.Status == "deleted" && r.Action != "delete_product" {
		return nil, ErrNotFound
	}
	if r.Action == "draft_product" || r.Action == "preview_product" {
		return s.merchantProductView(row, actor.ID)
	}
	if r.Action == "fixed_content" {
		var content string
		err := s.repo.Within(ctx, row.ShopID, func(tx Tx) error {
			var variant Variant
			if err := tx.Get("variants", r.ChildID, &variant); err != nil {
				return err
			}
			if variant.ProductID != r.ID || variant.Legacy == nil || variant.Legacy.Template != "fixed-content" {
				return ErrNotFound
			}
			content = variant.Legacy.FixedContent
			return nil
		})
		return map[string]any{"content": content}, err
	}
	if r.Action == "create_variant" || r.Action == "save_variant" || r.Action == "variant_enabled" {
		return s.saveLegacyVariant(ctx, actor, row, r)
	}
	var reviewRoute marketreview.Route
	if r.Action == "submit_product" {
		reviewRoute = s.review.Route(ctx)
	}
	err = s.review.With(ctx, func(reviewModes marketreview.Modes) error {
		return s.repo.Within(ctx, row.ShopID, func(tx Tx) error {
			var p Product
			if err := tx.Get("products", r.ID, &p); err != nil {
				return err
			}
			m := p.Legacy
			if m == nil {
				return ErrUnavailable
			}
			if m.Status == "deleted" {
				if r.Action == "delete_product" {
					return nil
				}
				return ErrNotFound
			}
			switch r.Action {
			case "submit_product":
				if err := checkSubmittedPrices(tx, p); err != nil {
					return err
				}
				terms, err := readLegacyTerms(tx)
				if err != nil {
					return err
				}
				if terms == nil {
					return ErrSellerTermsNotConfigured
				}
				if effectiveVisibility(m.Visibility, m.TestMode) == "private" {
					return ErrInvalid
				}
				if m.Status != "draft" && m.Status != "rejected" {
					return ErrConflict
				}
				m.Status = "pending"
				p.Published = false
				parts := []string{p.Title, m.Description}
				for _, link := range m.Links {
					parts = append(parts, link.Title)
				}
				text, textErr := marketreview.PublicText(parts...)
				version := ID(p.Title, m.Description, m.Links, m.UpdatedAt, p.AIReview.Sequence+1)
				if err := p.AIReview.Enqueue("product", p.ID, version, row.Owner.ID, reviewModes.Store, reviewRoute, text, textErr, time.Now().Unix()); err != nil {
					return err
				}
			case "review_product":
				var in struct {
					Approve bool   `json:"approve"`
					Note    string `json:"note"`
				}
				if err := legacyDecode(r.Body, &in); err != nil {
					return err
				}
				if len(in.Note) > 4000 {
					return ErrInvalid
				}
				if m.Status != "pending" && !p.AIReview.Automatic() {
					return ErrConflict
				}
				if in.Approve {
					terms, err := readLegacyTerms(tx)
					if err != nil {
						return err
					}
					if terms == nil {
						return ErrSellerTermsNotConfigured
					}
					m.Status = "published"
					p.Published = true
					m.Approved = true
				} else {
					m.Status = "rejected"
					p.Published = false
					m.Approved = false
				}
				m.ReviewedBy = reviewer
				m.ReviewedAt = time.Now().Unix()
				m.ReviewNote = in.Note
				p.AIReview.Invalidate("overridden", time.Now().Unix())
			case "unlist_product":
				p.AIReview.Invalidate("stale", time.Now().Unix())
				m.Status = "unlisted"
				p.Published = false
			case "delete_product":
				// Retire the listing and its review together, retaining order and inventory history.
				p.AIReview.Invalidate("stale", time.Now().Unix())
				m.Status = "deleted"
				p.Published = false
			case "paused":
				var in struct {
					Paused *bool `json:"paused"`
				}
				if legacyDecode(r.Body, &in) != nil || in.Paused == nil {
					return ErrInvalid
				}
				if !m.Approved || (m.Status != "published" && m.Status != "paused") {
					return ErrConflict
				}
				if *in.Paused {
					m.Status = "paused"
					p.Published = false
				} else {
					m.Status = "published"
					p.Published = true
				}
			case "listing":
				var in struct {
					Listed *bool `json:"listed"`
				}
				if legacyDecode(r.Body, &in) != nil || in.Listed == nil {
					return ErrInvalid
				}
				if *in.Listed {
					if m.Status != "unlisted" || m.ReviewedAt == 0 || !m.Approved {
						return ErrConflict
					}
					terms, err := readLegacyTerms(tx)
					if err != nil {
						return err
					}
					if terms == nil {
						return ErrSellerTermsNotConfigured
					}
					m.Status = "published"
					p.Published = true
				} else {
					m.Status = "unlisted"
					p.Published = false
				}
			case "sale_limit", "sales_availability":
				var field struct {
					Limit     json.RawMessage `json:"sale_limit"`
					Available json.RawMessage `json:"available_count"`
				}
				if legacyDecode(r.Body, &field) != nil {
					return ErrInvalid
				}
				raw, extra := field.Limit, field.Available
				if r.Action == "sales_availability" {
					raw, extra = field.Available, field.Limit
				}
				if len(raw) == 0 || len(extra) != 0 {
					return ErrInvalid
				}
				if bytes.Equal(raw, []byte("null")) {
					m.SaleLimit = nil
					break
				}
				var limit int64
				if json.Unmarshal(raw, &limit) != nil || limit < 0 {
					return ErrInvalid
				}
				if r.Action == "sales_availability" {
					stats, ok := tx.(interface{ paidProductQuantity(string) (int64, error) })
					if !ok {
						return ErrUnavailable
					}
					paid, err := stats.paidProductQuantity(p.ID)
					if err != nil {
						return err
					}
					if paid < 0 || limit > legacySafeInteger-paid {
						return ErrInvalid
					}
					limit += paid
				}
				m.SaleLimit = &limit
			default:
				return ErrUnavailable
			}
			m.UpdatedAt = time.Now().Unix()
			vs, err := variantsFor(tx, p.ID)
			if err != nil {
				return err
			}
			if err := snapshotLegacy(&p, row.Owner, vs); err != nil {
				return err
			}
			return tx.Put("products", p.ID, p)
		})
	})
	return nil, err
}

func validateLegacyVariant(in LegacyVariantInput, floor int64) error {
	if !Text(in.Name, 200) || !validListingPrice(in.PriceQuota, floor) {
		return ErrInvalid
	}
	if stockTemplate(in.Template) {
		if in.FixedContent != nil && *in.FixedContent != "" {
			return ErrInvalid
		}
		return nil
	}
	if in.Template == "card" || in.Template == "account" {
		return ErrUnavailable
	}
	if in.Template != "fixed-content" {
		return ErrInvalid
	}
	if in.FixedContent == nil || !Text(*in.FixedContent, 16000) {
		return ErrInvalid
	}
	return nil
}
func newLegacyVariant(id, productID string, in LegacyVariantInput, now int64) Variant {
	metadata := &LegacyVariantMetadata{Template: in.Template, Enabled: in.Enabled, CreatedAt: now, UpdatedAt: now}
	if in.FixedContent != nil {
		metadata.FixedContent = *in.FixedContent
	}
	return Variant{ID: id, ProductID: productID, Title: in.Name, Price: Price{Amount: in.PriceQuota, Unit: "credits"}, TrackStock: stockTemplate(in.Template), Quota: -1, Legacy: metadata}
}

func validateLegacyInput(in LegacyProductInput) error {
	if !Text(in.Title, 200) || len(in.Description) > 128000 || len(in.Contact) > 4000 || len(in.ImageURLs) > 30 || len(in.Links) > 30 || in.PriceQuota < 0 {
		return ErrInvalid
	}
	if in.CategoryID != nil && *in.CategoryID != "" && !categoryID(*in.CategoryID) {
		return ErrInvalid
	}
	if in.Visibility != nil && *in.Visibility != "public" && *in.Visibility != "registered" && *in.Visibility != "private" {
		return ErrInvalid
	}
	if in.PurchaseLoginRequired != nil && !*in.PurchaseLoginRequired {
		return ErrUnavailable
	}
	if in.MaxQuantityPerBuyer != nil && (*in.MaxQuantityPerBuyer < 1 || *in.MaxQuantityPerBuyer > 1000000) {
		return ErrInvalid
	}
	if in.MaxQuantityPerOrder != nil && (*in.MaxQuantityPerOrder < 1 || *in.MaxQuantityPerOrder > 1000000) {
		return ErrInvalid
	}
	if in.DeliveryStrategy != "" && in.DeliveryStrategy != "sequential" {
		return ErrUnavailable
	}
	for _, p := range in.PaymentMethods {
		if p != "balance" {
			return ErrUnavailable
		}
	}
	if len(in.PaymentMethods) != 1 {
		return ErrInvalid
	}
	for _, raw := range in.ImageURLs {
		u, err := url.Parse(raw)
		if err != nil || u.User != nil || (u.Scheme != "https" && u.Scheme != "http") || u.Host == "" {
			return ErrInvalid
		}
	}
	for _, l := range in.Links {
		u, err := url.Parse(l.URL)
		if !Text(l.Title, 200) || len(l.Description) > 4000 || err != nil || u.User != nil || (u.Scheme != "https" && u.Scheme != "http") || u.Host == "" {
			return ErrInvalid
		}
	}
	if len(in.Variants) > 30 {
		return ErrInvalid
	}
	return nil
}
func (s *Service) saveLegacyProduct(ctx context.Context, token string, actor Account, r LegacyRequest) (any, error) {
	var in LegacyProductInput
	if err := legacyDecode(r.Body, &in); err != nil {
		return nil, err
	}
	if in.EmailPickupLink && s.pickupMail == nil {
		return nil, ErrUnavailable
	}
	if err := validateLegacyInput(in); err != nil {
		return nil, err
	}
	if in.CategoryID != nil && *in.CategoryID != "" {
		if _, err := s.readCategory(ctx, *in.CategoryID, true); err != nil {
			return nil, err
		}
	}
	var shop Shop
	var p Product
	if r.ID == "" {
		var err error
		shop, err = s.legacyShop(ctx, actor)
		if err != nil {
			return nil, err
		}
		p.ID, err = legacyRandomID()
		if err != nil {
			return nil, err
		}
	} else {
		row, err := s.LocateProduct(ctx, r.ID)
		if err != nil {
			return nil, err
		}
		if row.Owner != actor {
			return nil, ErrForbidden
		}
		if err := s.requireLocalProductSource(ctx, actor, r.ID); err != nil {
			return nil, err
		}
		shop = Shop{ID: row.ShopID, Owner: row.Owner}
		p = row.Product
		if p.Legacy == nil {
			return nil, ErrUnavailable
		}
	}
	now := time.Now().Unix()
	err := s.repo.Within(ctx, shop.ID, func(tx Tx) error {
		if r.ID != "" {
			if err := tx.Get("products", p.ID, &p); err != nil {
				return err
			}
			if p.Legacy == nil || p.Legacy.Status == "deleted" {
				return ErrNotFound
			}
		}
		floor, err := tx.MinimumUnitPrice()
		if err != nil {
			return err
		}
		fresh := p.Legacy == nil
		old := p.Legacy
		p.AIReview.Invalidate("stale", now)
		m := &LegacyProductMetadata{Description: in.Description, ImageURLs: in.ImageURLs, Contact: in.Contact, Links: in.Links, Visibility: "public", PurchaseLoginRequired: true, MaxQuantityPerOrder: in.MaxQuantityPerOrder, MaxQuantityPerBuyer: in.MaxQuantityPerBuyer, Template: in.Template, DeliveryStrategy: "sequential", PaymentMethods: in.PaymentMethods, PickupLoginRequired: in.PickupLoginRequired, PickupCodeRequired: in.PickupCodeRequired, EmailPickupLink: in.EmailPickupLink, Status: "draft", CreatedAt: now, UpdatedAt: now}
		if m.ImageURLs == nil {
			m.ImageURLs = []string{}
		}
		if m.Links == nil {
			m.Links = []LegacyLink{}
		}
		if old != nil {
			m.Visibility = effectiveVisibility(old.Visibility, old.TestMode)
		}
		if in.Visibility != nil {
			m.Visibility = *in.Visibility
		}
		if in.TestMode != nil {
			if in.Visibility != nil && *in.TestMode != (m.Visibility == "private") {
				return ErrInvalid
			}
			if *in.TestMode {
				m.Visibility = "private"
			} else if m.Visibility == "private" {
				m.Visibility = "public"
			}
		}
		m.TestMode = m.Visibility == "private"
		if old != nil {
			m.CreatedAt = old.CreatedAt
			m.SaleLimit = old.SaleLimit
			m.CategoryID = old.CategoryID
		}
		if in.CategoryID != nil {
			m.CategoryID = *in.CategoryID
		}
		p.Title = in.Title
		p.Published = false
		p.Legacy = m
		if fresh {
			inputs := in.Variants
			if len(inputs) == 0 {
				inputs = []LegacyVariantInput{{Name: "Default", PriceQuota: in.PriceQuota, Template: in.Template, Enabled: true, FixedContent: in.FixedContent}}
			}
			for i, v := range inputs {
				if err := validateLegacyVariant(v, floor); err != nil {
					return err
				}
				id, err := legacyRandomID()
				if err != nil {
					return err
				}
				variant := newLegacyVariant(id, p.ID, v, now)
				if i == 0 {
					m.DefaultVariantID = id
					m.Template = v.Template
				}
				if err := tx.Put("variants", id, variant); err != nil {
					return err
				}
			}
		} else {
			if len(in.Variants) != 0 {
				return ErrInvalid
			}
			m.DefaultVariantID = old.DefaultVariantID
			var v Variant
			if err := tx.Get("variants", m.DefaultVariantID, &v); err != nil {
				return err
			}
			if v.Legacy == nil {
				return ErrUnavailable
			}
			if in.FixedContent != nil {
				if v.Legacy.Template != "fixed-content" && *in.FixedContent != "" {
					return ErrInvalid
				}
				if v.Legacy.Template == "fixed-content" && !Text(*in.FixedContent, 16000) {
					return ErrInvalid
				}
				v.Legacy.FixedContent = *in.FixedContent
			}
			if in.Template != "" && in.Template != v.Legacy.Template {
				return ErrInvalid
			}
			if !validListingPrice(in.PriceQuota, floor) {
				return ErrInvalid
			}
			v.Price = Price{Amount: in.PriceQuota, Unit: "credits"}
			v.Legacy.UpdatedAt = now
			if err := tx.Put("variants", v.ID, v); err != nil {
				return err
			}
		}
		vs, err := variantsFor(tx, p.ID)
		if err != nil {
			return err
		}
		if err := snapshotLegacy(&p, actor, vs); err != nil {
			return err
		}
		return tx.Put("products", p.ID, p)
	})
	if err != nil {
		return nil, err
	}
	row, err := s.LocateProduct(ctx, p.ID)
	if err != nil {
		return nil, err
	}
	return s.merchantProductView(row, actor.ID)
}

func (s *Service) saveLegacyVariant(ctx context.Context, actor Account, row LocatedProduct, r LegacyRequest) (any, error) {
	if err := s.requireLocalProductSource(ctx, actor, row.Product.ID); err != nil {
		return nil, err
	}
	var out Variant
	err := s.repo.Within(ctx, row.ShopID, func(tx Tx) error {
		var p Product
		if err := tx.Get("products", row.Product.ID, &p); err != nil {
			return err
		}
		if p.Legacy == nil {
			return ErrUnavailable
		}
		if p.Legacy.Status == "deleted" {
			return ErrNotFound
		}
		now := time.Now().Unix()
		floor, err := tx.MinimumUnitPrice()
		if err != nil {
			return err
		}
		if r.Action == "create_variant" {
			var in LegacyVariantInput
			if legacyDecode(r.Body, &in) != nil {
				return ErrInvalid
			}
			if err := validateLegacyVariant(in, floor); err != nil {
				return err
			}
			id, err := legacyRandomID()
			if err != nil {
				return err
			}
			out = newLegacyVariant(id, p.ID, in, now)
		} else {
			if err := tx.Get("variants", r.ChildID, &out); err != nil {
				return err
			}
			if out.ProductID != p.ID || out.Legacy == nil {
				return ErrForbidden
			}
			if r.Action == "variant_enabled" {
				var in struct {
					Enabled *bool `json:"enabled"`
				}
				if legacyDecode(r.Body, &in) != nil || in.Enabled == nil {
					return ErrInvalid
				}
				if *in.Enabled && !validListingPrice(out.Price.Amount, floor) {
					return ErrInvalid
				}
				out.Legacy.Enabled = *in.Enabled
			} else {
				var in LegacyVariantInput
				if legacyDecode(r.Body, &in) != nil {
					return ErrInvalid
				}
				if in.Template != out.Legacy.Template {
					return ErrInvalid
				}
				if in.FixedContent == nil {
					fixed := out.Legacy.FixedContent
					in.FixedContent = &fixed
				}
				if err := validateLegacyVariant(in, floor); err != nil {
					return err
				}
				out.Title = in.Name
				out.Price = Price{Amount: in.PriceQuota, Unit: "credits"}
				out.Legacy.Template = in.Template
				out.Legacy.Enabled = in.Enabled
				out.Legacy.FixedContent = *in.FixedContent
			}
			out.Legacy.UpdatedAt = now
		}
		if err := tx.Put("variants", out.ID, out); err != nil {
			return err
		}
		p.Published = false
		p.Legacy.Status = "draft"
		p.AIReview.Invalidate("stale", time.Now().Unix())
		p.Legacy.Approved = false
		p.Legacy.ReviewedAt = 0
		p.Legacy.ReviewedBy = 0
		p.Legacy.ReviewNote = ""
		p.Legacy.UpdatedAt = now
		vs, err := variantsFor(tx, p.ID)
		if err != nil {
			return err
		}
		if err := snapshotLegacy(&p, actor, vs); err != nil {
			return err
		}
		return tx.Put("products", p.ID, p)
	})
	if err != nil {
		return nil, err
	}
	return legacyVariantView(out, row.Product.Legacy.DefaultVariantID, false), nil
}

func snapshotLegacy(p *Product, owner Account, vs []Variant) error {
	view, err := legacyProductView(LocatedProduct{Owner: owner, Product: *p, Variants: vs}, false, false)
	if err != nil {
		return err
	}
	view["review_note"] = ""
	view["reviewed_by"] = 0
	raw, err := json.Marshal(view)
	if err != nil {
		return err
	}
	p.LegacyPublic = raw
	p.LegacyPublicVersion = 1
	return nil
}
func legacyVariantView(v Variant, defaultID string, ready bool) map[string]any {
	m := v.Legacy
	unlimited := !v.TrackStock
	available := v.Stock - v.Reserved
	if unlimited {
		available = -1
	}
	sale := available
	if v.Quota >= 0 && (sale < 0 || sale > v.Quota-v.Claimed) {
		sale = v.Quota - v.Claimed
	}
	if sale < 0 && v.Quota >= 0 {
		sale = 0
	}
	paused := !ready || !m.Enabled || (v.TrackStock && available <= 0) || (v.Quota >= 0 && v.Claimed >= v.Quota)
	return map[string]any{"id": v.ID, "product_id": v.ProductID, "name": v.Title, "price_quota": v.Price.Amount, "template": m.Template, "enabled": m.Enabled, "created_at": m.CreatedAt, "updated_at": m.UpdatedAt, "is_default": v.ID == defaultID, "unlimited_supply": unlimited, "inventory_total": v.Stock, "inventory_available": available, "reserved_stock": v.Reserved, "sale_available": sale, "trading_paused": paused}
}
func legacyProductView(row LocatedProduct, public, ready bool) (map[string]any, error) {
	return legacyProductViewFor(row, public, ready, true, 0)
}
func legacyProductViewFor(row LocatedProduct, public, ready, stockReady bool, viewer int64) (map[string]any, error) {
	p := row.Product
	m := p.Legacy
	if m == nil {
		// Versioned snapshots keep their strict legacy validation. Native
		// records have neither legacy metadata nor a legacy public snapshot.
		if p.LegacyPublicVersion != 0 || len(p.LegacyPublic) != 0 && string(p.LegacyPublic) != "null" {
			return publicViewFor(row, viewer)
		}
		return nativeProductView(row, public)
	}
	if public {
		visible, err := productVisibleTo(row, viewer)
		if err != nil {
			return nil, err
		}
		if !visible {
			return nil, ErrNotFound
		}
	}
	if len(row.Variants) == 0 {
		return nil, ErrUnavailable
	}
	variants := []map[string]any{}
	var price, min, max, stock, inventoryTotal, reserved, claimed, quotaConsumed int64
	min = -1
	unlimited := false
	tradable := false
	for _, v := range row.Variants {
		if v.Legacy == nil || v.Price.Unit != "credits" || !v.Price.valid() || v.Price.Amount > legacySafeInteger || v.Claimed < 0 || quotaConsumed > legacySafeInteger-v.Claimed {
			return nil, ErrUnavailable
		}
		quotaConsumed += v.Claimed
		view := legacyVariantView(v, m.DefaultVariantID, ready && validListingPrice(v.Price.Amount, row.listingFloor()) && (!stockTemplate(v.Legacy.Template) || stockReady))
		if v.ID == m.DefaultVariantID {
			price = v.Price.Amount
		}
		if v.Legacy.Enabled {
			if min < 0 || v.Price.Amount < min {
				min = v.Price.Amount
			}
			if v.Price.Amount > max {
				max = v.Price.Amount
			}
			unlimited = unlimited || !v.TrackStock
			tradable = tradable || !view["trading_paused"].(bool)
		}
		if v.TrackStock {
			if v.Stock-v.Reserved < 0 || stock > legacySafeInteger-(v.Stock-v.Reserved) || inventoryTotal > legacySafeInteger-v.Stock {
				return nil, ErrUnavailable
			}
			stock += v.Stock - v.Reserved
			inventoryTotal += v.Stock
		}
		variants = append(variants, view)
	}
	if row.Stats != nil {
		reserved = row.Stats.ReservedQuantity
		claimed = row.Stats.PaidQuantity
	}
	if min < 0 {
		min = price
	}
	purchaseReady, err := productPurchaseReady(row, Account{Kind: "personal", ID: viewer})
	if err != nil {
		return nil, err
	}
	paused := !tradable || !purchaseReady || (m.SaleLimit != nil && quotaConsumed >= *m.SaleLimit)
	saleAvailable := stock
	if unlimited {
		saleAvailable = -1
	}
	if m.SaleLimit != nil {
		remaining := *m.SaleLimit - quotaConsumed
		if remaining < 0 {
			remaining = 0
		}
		if saleAvailable < 0 || saleAvailable > remaining {
			saleAvailable = remaining
		}
	}
	methods := []string{}
	if !paused {
		methods = append(methods, m.PaymentMethods...)
	}
	tags := []string{"out_of_stock"}
	if paused && (unlimited || stock > 0) {
		tags = []string{"trading_paused"}
	} else if !paused {
		tags = []string{"in_stock"}
	}
	reviewNote := m.ReviewNote
	reviewer := m.ReviewedBy
	if public {
		reviewNote = ""
		reviewer = 0
	}
	return map[string]any{"id": p.ID, "seller_id": row.Owner.ID, "category_id": m.CategoryID, "title": p.Title, "description": m.Description, "image_urls": m.ImageURLs, "contact": m.Contact, "links": m.Links, "price_quota": price, "test_mode": m.TestMode, "visibility": effectiveVisibility(m.Visibility, m.TestMode), "purchase_login_required": m.PurchaseLoginRequired, "sale_limit": m.SaleLimit, "max_quantity_per_order": m.MaxQuantityPerOrder, "max_quantity_per_buyer": m.MaxQuantityPerBuyer, "template": m.Template, "delivery_strategy": m.DeliveryStrategy, "payment_methods": methods, "pickup_login_required": m.PickupLoginRequired, "pickup_code_required": m.PickupCodeRequired, "email_pickup_link": m.EmailPickupLink, "status": m.Status, "review_note": reviewNote, "reviewed_by": reviewer, "reviewed_at": m.ReviewedAt, "promotion_expires_at": 0, "created_at": m.CreatedAt, "updated_at": m.UpdatedAt, "official": false, "unlimited_supply": unlimited, "available_stock": stock, "paid_quantity": claimed, "reserved_quantity": reserved, "sale_available": saleAvailable, "trading_paused": paused, "default_variant_id": m.DefaultVariantID, "variants": variants, "inventory_total": inventoryTotal, "inventory_available": stock, "price_min_quota": min, "price_max_quota": max, "display_tags": tags}, nil
}

// Merchant forms edit stored settings even when a draft, stock or funds gate
// pauses checkout. Public and saved-product views keep their availability rules.
func (s *Service) merchantProductView(row LocatedProduct, viewer int64) (map[string]any, error) {
	view, err := s.publicLegacyViewFor(row, false, viewer)
	if err != nil {
		return nil, err
	}
	if row.Product.Legacy != nil {
		view["payment_methods"] = append([]string{}, row.Product.Legacy.PaymentMethods...)
	}
	return view, nil
}

func (s *Service) publicLegacyView(row LocatedProduct, public bool) (map[string]any, error) {
	return s.publicLegacyViewFor(row, public, 0)
}
func (s *Service) publicLegacyViewFor(row LocatedProduct, public bool, viewer int64) (map[string]any, error) {
	ready := s.funds.Available()
	if viewer > 0 && row.Owner == (Account{Kind: "personal", ID: viewer}) && !s.selfPurchaseAvailable() {
		ready = false
	}
	view, err := legacyProductViewFor(row, public, ready, s.StockReady(), viewer)
	if err == nil && view["record_kind"] == nil {
		view["record_kind"] = "legacy"
	}
	return view, err
}

// The notice is the merchant-store-v1 purchase disclaimer.
const legacyDisclaimerText = `Third-party products are sold and delivered by the listed merchant. Please read the description, delivery conditions, price and merchant contact details before ordering. The official badge identifies products sold by a current platform administrator; other products are independent merchant products.

The platform provides listing review, payment records and delivery links. A listing review is not a guarantee of product quality, suitability, legality or continued availability. Contact the merchant first about product issues, and keep your order number and payment record when requesting platform assistance. The platform may pause products or investigate reports.

Digital text and activation codes may be revealed immediately after confirmed payment. Do not share your private delivery link or pickup code. Check the merchant's stated terms before buying; any refund request must be handled according to the applicable order and payment terms.

Some products are eligible for refunds and some are not. Ask the seller about the refund terms for this product before placing an order. The platform does not guarantee a refund.

Payments credited to a merchant's platform balance cannot be withdrawn and may only be used for consumption on the platform. External merchant gateways receive the payment directly, while the platform charges the merchant a service fee in credits.

By accepting, you confirm that you have read these terms and understand that you are purchasing from the named third-party merchant. You can reopen this notice at any time from the shop.`
