package store

import (
	"context"
	"errors"
	"math"
	"time"
)

type Purchase struct {
	ssmcpSKU      *SSMCPStoreSKU
	PickupEmail   string                `json:"-"`
	ShopID        string                `json:"shop_id"`
	VariantID     string                `json:"variant_id"`
	Buyer         Account               `json:"buyer"`
	Quantity      int64                 `json:"quantity"`
	Key           string                `json:"key"`
	PromotionCode string                `json:"promotion_code,omitempty"`
	RequireFree   bool                  `json:"require_free,omitempty"`
	PickupCode    string                `json:"-"`
	Policy        *LegacyCheckoutPolicy `json:"-"`
	Created       *bool                 `json:"-"`
}

// LimitNewPurchasesToCardKeys installs the production admission policy before
// exposing the service. Configured first-party relay SKUs are matched by their
// complete trusted tuple; a request cannot opt in by selecting a public route.
func (s *Service) LimitNewPurchasesToCardKeys(relay []SSMCPStoreSKU) error {
	if err := ValidateSSMCPStoreSKUs(relay); err != nil {
		return err
	}
	s.firstPartyRelay = append([]SSMCPStoreSKU(nil), relay...)
	s.cardKeyOnly = true
	return nil
}

// newPurchaseAllowed is shared by the transaction gate and buyer projections.
func (s *Service) newPurchaseAllowed(row LocatedProduct, v Variant) bool {
	if !s.cardKeyOnly || (row.Product.Legacy != nil && v.Legacy != nil && v.Legacy.Template == "card-key") {
		return true
	}
	for _, binding := range s.firstPartyRelay {
		if binding.VariantID == v.ID && binding.product(row) {
			return true
		}
	}
	return false
}

func (s *Service) Purchase(ctx context.Context, token string, p Purchase) (Order, error) {
	if !Key(p.Key) || p.Quantity <= 0 || !p.Buyer.Valid() {
		return Order{}, ErrInvalid
	}
	if p.VariantID == walletTopupID {
		return Order{}, ErrForbidden
	}
	actor, err := s.check(ctx, token, p.Buyer, Spend)
	if err != nil {
		return Order{}, err
	}
	protection, err := protectPickup(p.PickupCode)
	if err != nil {
		return Order{}, err
	}
	id := ID("order", p.Buyer, actor, p.Key)
	hash := ID(p)
	var out Order
	err = s.repo.Within(ctx, p.ShopID, func(tx Tx) error {
		if err := tx.Get("orders", id, &out); err == nil {
			if p.ssmcpSKU != nil && !p.ssmcpSKU.order(p.ShopID, out) {
				return ErrForbidden
			}
			if p.Created != nil {
				*p.Created = false
			}
			if out.RequestHash != hash {
				return ErrConflict
			}
			if err := checkOrderPickup(tx, out, p.PickupCode); err != nil {
				return err
			}
			return s.checkPickupEmail(tx, p.ShopID, out, p.PickupEmail)
		} else if !errors.Is(err, ErrNotFound) {
			return err
		}
		if p.PromotionCode != "" {
			return ErrInvalid
		}
		var shop Shop
		if err := tx.Get("shops", p.ShopID, &shop); err != nil {
			return err
		}
		if shop.Owner == p.Buyer && !s.selfPurchaseAvailable() {
			return ErrPaymentUnavailable
		}
		var v Variant
		if err := tx.Get("variants", p.VariantID, &v); err != nil {
			return err
		}
		var product Product
		if err := tx.Get("products", v.ProductID, &product); err != nil {
			return err
		}
		if !s.newPurchaseAllowed(LocatedProduct{ShopID: p.ShopID, Product: product, Owner: shop.Owner}, v) {
			return ErrForbidden
		}
		if p.ssmcpSKU != nil && (p.ssmcpSKU.ShopID != p.ShopID || p.ssmcpSKU.VariantID != v.ID || p.ssmcpSKU.ProductID != product.ID || p.ssmcpSKU.seller() != shop.Owner) {
			return ErrForbidden
		}
		if p.ssmcpSKU != nil {
			if !mainlandPublished(product) {
				return ErrNotFound
			}
			if err := tx.CheckMainlandSKU(*p.ssmcpSKU); err != nil {
				return err
			}
		}
		visible, err := productVisibleTo(LocatedProduct{Owner: shop.Owner, Product: product}, actor)
		if err != nil {
			return err
		}
		if !visible {
			return ErrConflict
		}
		ready, err := productPurchaseReady(LocatedProduct{Owner: shop.Owner, Product: product}, p.Buyer)
		if err != nil {
			return err
		}
		if !ready {
			return ErrConflict
		}
		if !v.Price.valid() {
			return ErrInvalid
		}
		if product.Legacy == nil && (p.RequireFree || p.PickupCode != "" || p.PickupEmail != "") {
			return ErrInvalid
		}
		if product.Legacy != nil {
			m := product.Legacy
			floor, err := tx.MinimumUnitPrice()
			if err != nil {
				return err
			}
			if !validListingPrice(v.Price.Amount, floor) {
				return ErrInvalid
			}
			if m.EmailPickupLink || p.PickupEmail != "" {
				if s.pickupMail == nil {
					return ErrUnavailable
				}
				if !pickupEmailValid(p.PickupEmail) {
					return ErrInvalid
				}
			}
			if v.Legacy == nil || !v.Legacy.Enabled || v.Price.Unit != "credits" {
				return ErrConflict
			}
			if m.PickupCodeRequired && protection == nil {
				return ErrInvalid
			}
			if m.MaxQuantityPerOrder != nil && p.Quantity > *m.MaxQuantityPerOrder {
				return ErrPurchaseLimit
			}
			if m.MaxQuantityPerBuyer != nil {
				used, err := buyerProductQuantity(tx, product.ID, p.Buyer)
				if err != nil {
					return err
				}
				if used >= *m.MaxQuantityPerBuyer || p.Quantity > *m.MaxQuantityPerBuyer-used {
					return ErrPurchaseLimit
				}
			}
			if m.SaleLimit != nil {
				vs, err := variantsFor(tx, product.ID)
				if err != nil {
					return err
				}
				var claimed int64
				for _, existing := range vs {
					if existing.Claimed < 0 || claimed > math.MaxInt64-existing.Claimed {
						return ErrInvalid
					}
					claimed += existing.Claimed
				}
				if claimed >= *m.SaleLimit || p.Quantity > *m.SaleLimit-claimed {
					return ErrSoldOut
				}
			}
		}
		var frozenTerms *legacySellerTerms
		var termsAcceptedAt int64
		if product.Legacy != nil {
			if p.Policy == nil {
				return ErrSellerTermsRequired
			}
			var err error
			frozenTerms, termsAcceptedAt, err = freezeLegacyTerms(tx, actor, p.Key, p.Policy)
			if err != nil {
				return err
			}
		}
		unitPrice := v.Price
		if unitPrice.Amount > math.MaxInt64/p.Quantity {
			return ErrInvalid
		}
		total := Price{Amount: unitPrice.Amount * p.Quantity, Currency: unitPrice.Currency, Unit: unitPrice.Unit}
		if p.RequireFree && total.Amount != 0 {
			return ErrConflict
		}
		if product.Legacy != nil && total.Amount == 0 && !p.RequireFree {
			return ErrConflict
		}
		// This is the price reread under the shop transaction lock. A prior
		// catalogue read cannot guard concurrent repricing before reservation.
		if product.Legacy != nil && total.Amount > legacySafeInteger {
			return ErrInvalid
		}
		// Even order reservation is disabled for paid goods until the Rust adapter is ready.
		if total.Amount > 0 && !s.funds.Available() {
			return ErrPaymentUnavailable
		}
		if total.Amount > 0 {
			if supported, ok := s.funds.(interface{ Supports(Price) bool }); ok && !supported.Supports(total) {
				return ErrPaymentUnavailable
			}
		}
		if product.Legacy != nil && stockTemplate(v.Legacy.Template) && !s.StockReady() {
			return ErrUnavailable
		}
		if err := v.reserve(p.Quantity); err != nil {
			return err
		}
		var stockIDs []string
		if product.Legacy != nil && stockTemplate(v.Legacy.Template) {
			if !v.TrackStock {
				return ErrConflict
			}
			stockIDs, err = allocateStock(tx, v, id, p.Quantity, product.Legacy.DeliveryStrategy == "random")
			if err != nil {
				return err
			}
		}
		out = Order{ID: id, Buyer: p.Buyer, Seller: shop.Owner, CreatedBy: actor, VariantID: v.ID, Title: v.Title, ProductTitle: product.Title, Quantity: p.Quantity, UnitPrice: unitPrice, Total: total, State: AwaitingPayment, RequestHash: hash, StockItems: stockIDs}
		if product.Legacy != nil {
			out.Legacy = &LegacyOrderMetadata{ProductID: product.ID, PaymentMethod: "balance", CreatedAt: time.Now().Unix(), DeliveryTemplate: v.Legacy.Template}
			out.Legacy.SellerTermsVersion = frozenTerms.Version
			out.Legacy.SellerTermsContent = frozenTerms.Content
			out.Legacy.SellerTermsAcceptedAt = termsAcceptedAt
			loginRequired := product.Legacy.PickupLoginRequired
			out.Legacy.PickupLoginRequired = &loginRequired
			out.Legacy.EmailPickupLink = p.PickupEmail != ""
			out.Legacy.PickupCodeRequired = protection != nil
			if protection != nil {
				if err := tx.Put("commands", ID("legacy-order-pickup-v1", out.ID), protection); err != nil {
					return err
				}
			}
			if err := tx.Put("commands", ID("legacy-order-delivery-v1", out.ID), struct {
				Content string `json:"content"`
			}{v.Legacy.FixedContent}); err != nil {
				return err
			}
		}
		if p.Created != nil {
			*p.Created = true
		}
		if total.Amount == 0 {
			out.State = Paid
			if out.Legacy != nil {
				delivery := v.Legacy.FixedContent
				if stockOrder(out) {
					if err := moveStock(tx, out, stockReserved, stockDelivered); err != nil {
						return err
					}
					delivery = stockDeliverySummary(out.StockItems)
				} else if v.Legacy.Template != "fixed-content" || !Text(v.Legacy.FixedContent, 16000) {
					return ErrUnavailable
				}
				// A seller's free coupon is a zero-value purchase. Consume the
				// reserved goods and save delivery atomically without issuing a
				// financial command or a synthetic payment receipt.
				v.Reserved -= out.Quantity
				if v.TrackStock {
					v.Stock -= out.Quantity
				}
				out.Legacy.PaymentMethod = "free"
				out.Legacy.PaidAt = time.Now().Unix()
				out.Delivered, out.Delivery, out.State = true, delivery, Settled
			}
		}
		if err := s.preparePickupMail(tx, p.ShopID, out, p.PickupEmail); err != nil {
			return err
		}
		if err := tx.Put("variants", v.ID, v); err != nil {
			return err
		}
		return tx.Put("orders", out.ID, out)
	})
	return out, err
}

type OrderChange struct {
	ShopID  string `json:"shop_id"`
	OrderID string `json:"order_id"`
	Action  string `json:"action"`
	Text    string `json:"text"`
}

func (s *Service) ChangeOrder(ctx context.Context, token string, c OrderChange) (Order, error) {
	var previous Order
	if err := s.repo.Within(ctx, c.ShopID, func(tx Tx) error { return tx.Get("orders", c.OrderID, &previous) }); err != nil {
		return Order{}, err
	}
	account, permission := previous.Seller, Manage
	switch c.Action {
	case "cancel", "request_refund", "pay":
		account, permission = previous.Buyer, Spend
	}
	if _, err := s.check(ctx, token, account, permission); err != nil {
		return Order{}, err
	}
	if c.Action == "pay" || c.Action == "refund" || c.Action == "settle" {
		return s.money(ctx, token, c)
	}
	var out Order
	err := s.repo.Within(ctx, c.ShopID, func(tx Tx) error {
		if err := tx.Get("orders", c.OrderID, &out); err != nil {
			return err
		}
		switch c.Action {
		case "cancel":
			if out.State == Cancelled {
				return nil
			}
			if out.State != AwaitingPayment && !(out.State == Paid && out.Total.Amount == 0 && out.RefundState == "") {
				return ErrConflict
			}
			if err := release(tx, &out); err != nil {
				return err
			}
			out.State = Cancelled
		case "fulfill":
			if !Text(c.Text, 4000) {
				return ErrInvalid
			}
			delivery := c.Text
			if stockOrder(out) {
				delivery = stockDeliverySummary(remainingStockItems(out))
			}
			if out.Delivered {
				if out.Delivery != delivery {
					return ErrConflict
				}
				return nil
			}
			if stockOrder(out) && !s.StockReady() {
				return ErrUnavailable
			}
			if out.State != Paid || out.RefundState == "requested" {
				return ErrConflict
			}
			quantity, err := remainingDeliveryQuantity(out)
			if err != nil || quantity <= 0 {
				return ErrConflict
			}
			var v Variant
			if err := tx.Get("variants", out.VariantID, &v); err != nil {
				return err
			}
			if v.Reserved < quantity || (v.TrackStock && v.Stock < quantity) {
				return ErrConflict
			}
			if stockOrder(out) {
				selection := out
				selection.StockItems = remainingStockItems(out)
				if err := moveStock(tx, selection, stockReserved, stockDelivered); err != nil {
					return err
				}
			}
			v.Reserved -= quantity
			if v.TrackStock {
				v.Stock -= quantity
			}
			if err := tx.Put("variants", v.ID, v); err != nil {
				return err
			}
			out.Delivered = true
			out.Delivery = delivery
			out.State = Fulfilled
		case "request_refund":
			if !Text(c.Text, 2000) {
				return ErrInvalid
			}
			if out.RefundState != "" {
				if out.RefundReason == c.Text {
					return nil
				}
				return ErrConflict
			}
			if out.State != Paid && out.State != Fulfilled && out.State != Settled {
				return ErrConflict
			}
			out.RefundState = "requested"
			out.RefundReason = c.Text
		case "reject_refund":
			if out.RefundState == "rejected" {
				return nil
			}
			if out.RefundState != "requested" || out.State == RefundPending {
				return ErrConflict
			}
			out.RefundState = "rejected"
		default:
			return ErrInvalid
		}
		return tx.Put("orders", out.ID, out)
	})
	return out, err
}
func release(tx Tx, o *Order) error {
	var v Variant
	if err := tx.Get("variants", o.VariantID, &v); err != nil {
		return err
	}
	quantity, err := remainingDeliveryQuantity(*o)
	if err != nil || quantity <= 0 {
		return ErrConflict
	}
	if err := v.release(quantity); err != nil {
		return err
	}
	// Undelivered per-unit items return to sale with the reservation.
	if len(o.StockItems) > 0 {
		selection := *o
		selection.StockItems = remainingStockItems(*o)
		if err := moveStock(tx, selection, stockReserved, stockAvailable); err != nil {
			return err
		}
	}
	return tx.Put("variants", v.ID, v)
}
