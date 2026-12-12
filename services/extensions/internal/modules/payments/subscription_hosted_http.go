// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package payments

import (
	"context"
	"encoding/json"
	"net/http"
	"strconv"

	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"
)

type hostedCheckout struct {
	ID        string `json:"id"`
	URL       string `json:"url"`
	ExpiresAt int64  `json:"expires_at"`
}

type hostedPurchase interface {
	orderAndCheckout() (proto.Message, *hostedCheckout)
}

func (v *StripePurchaseView) orderAndCheckout() (proto.Message, *hostedCheckout) {
	if v == nil || v.Order == nil {
		return nil, nil
	}
	return v.Order, (*hostedCheckout)(v.Checkout)
}

func (v *CreemPurchaseView) orderAndCheckout() (proto.Message, *hostedCheckout) {
	if v == nil || v.Order == nil {
		return nil, nil
	}
	return v.Order, (*hostedCheckout)(v.Checkout)
}

func (v *PancakePurchaseView) orderAndCheckout() (proto.Message, *hostedCheckout) {
	if v == nil || v.Order == nil {
		return nil, nil
	}
	return v.Order, (*hostedCheckout)(v.Checkout)
}

// Only the HTTP contract is shared. Each provider owns its order and event types,
// checkout creation, callback verification and Core calls.
type hostedSubscriptions[Order, Event proto.Message, View hostedPurchase] interface {
	Prepare(context.Context, string, string, int64, int64) (Order, error)
	Read(context.Context, string, string) (View, error)
	Confirm(context.Context, string, string) (View, error)
	Accept(context.Context, int64, *http.Request) (Event, error)
}

func hostedSubscriptionMux[Order, Event proto.Message, View hostedPurchase](s hostedSubscriptions[Order, Event, View]) *http.ServeMux {
	mux := http.NewServeMux()
	mux.HandleFunc("POST /orders", func(w http.ResponseWriter, r *http.Request) {
		user, err := userCredential(r)
		if err != nil {
			subscriptionHTTPError(w, err)
			return
		}
		var body struct {
			PlanID    string `json:"plan_id"`
			ChannelID string `json:"channel_id"`
		}
		if decodeUser(w, r, &body) != nil || len(r.Header.Values("Idempotency-Key")) != 1 {
			subscriptionHTTPError(w, ErrInvalid)
			return
		}
		plan, e1 := strconv.ParseInt(body.PlanID, 10, 64)
		channel, e2 := strconv.ParseInt(body.ChannelID, 10, 64)
		if e1 != nil || e2 != nil || plan <= 0 || channel <= 0 {
			subscriptionHTTPError(w, ErrInvalid)
			return
		}
		order, err := s.Prepare(r.Context(), user, r.Header.Get("Idempotency-Key"), plan, channel)
		if err != nil {
			subscriptionHTTPError(w, err)
			return
		}
		subscriptionJSON(w, order)
	})

	orderHandler := func(load func(context.Context, string, string) (View, error)) http.HandlerFunc {
		return func(w http.ResponseWriter, r *http.Request) {
			user, err := userCredential(r)
			if err != nil {
				subscriptionHTTPError(w, err)
				return
			}
			view, err := load(r.Context(), user, r.PathValue("id"))
			if err != nil {
				subscriptionHTTPError(w, err)
				return
			}
			order, c := view.orderAndCheckout()
			if order == nil {
				subscriptionHTTPError(w, ErrUnavailable)
				return
			}
			raw, err := (protojson.MarshalOptions{UseProtoNames: true, EmitUnpopulated: true}).Marshal(order)
			if err != nil {
				subscriptionHTTPError(w, ErrUnavailable)
				return
			}
			var checkout map[string]string
			if c != nil {
				checkout = map[string]string{"id": c.ID, "url": c.URL, "expires_at": strconv.FormatInt(c.ExpiresAt, 10)}
			}
			paymentJSON(w, http.StatusOK, map[string]any{"order": json.RawMessage(raw), "checkout": checkout})
		}
	}
	mux.HandleFunc("GET /orders/{id}", orderHandler(s.Read))
	mux.HandleFunc("POST /orders/{id}/confirm", orderHandler(s.Confirm))
	mux.HandleFunc("POST /callbacks/{channel}", func(w http.ResponseWriter, r *http.Request) {
		channel, err := strconv.ParseInt(r.PathValue("channel"), 10, 64)
		if err != nil || channel <= 0 {
			subscriptionHTTPError(w, ErrInvalid)
			return
		}
		receipt, err := s.Accept(r.Context(), channel, r)
		if err != nil {
			subscriptionHTTPError(w, err)
			return
		}
		subscriptionJSON(w, receipt)
	})

	return mux
}

func registerCancelRenewal(mux *http.ServeMux, cancel func(context.Context, string, string) error) {
	mux.HandleFunc("POST /orders/{id}/cancel-renewal", func(w http.ResponseWriter, r *http.Request) {
		user, err := userCredential(r)
		if err == nil {
			err = cancel(r.Context(), user, r.PathValue("id"))
		}
		if err != nil {
			subscriptionHTTPError(w, err)
			return
		}
		// Core still owns the final state after the provider accepts a request.
		w.Header().Set("Cache-Control", "no-store")
		w.WriteHeader(http.StatusAccepted)
	})
}

// Mount each handler under its own subscription prefix with the host admission guards.
func (s *StripeSubscriptions) Handler() http.Handler {
	mux := hostedSubscriptionMux(s)
	registerCancelRenewal(mux, s.CancelRenewal)
	return mux
}

func (s *CreemSubscriptions) Handler() http.Handler {
	mux := hostedSubscriptionMux(s)
	registerCancelRenewal(mux, s.CancelRenewal)
	return mux
}

func (s *PancakeSubscriptions) Handler() http.Handler {
	mux := hostedSubscriptionMux(s)
	mux.HandleFunc("GET /orders", func(w http.ResponseWriter, r *http.Request) {
		user, err := userCredential(r)
		if err != nil {
			subscriptionHTTPError(w, err)
			return
		}
		orders, err := s.List(r.Context(), user)
		if err != nil {
			subscriptionHTTPError(w, err)
			return
		}
		subscriptionJSON(w, orders)
	})

	return mux
}
