package payments

import (
	"context"
	"errors"
	"testing"
	"time"
)

type interruptedHold struct {
	Core
	after func()
}

func (c interruptedHold) Hold(ctx context.Context, user string, id int64, key string, n int64) (Receipt, error) {
	receipt, err := c.Core.Hold(ctx, user, id, key, n)
	c.after()
	return receipt, err
}

func TestRefundHoldSurvivesCancellation(t *testing.T) {
	h := setup(t)
	o := h.paid()
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	h.s.core = interruptedHold{Core: h.c, after: cancel}
	const request = "cancelled_hold_after_commit_01"
	_, err := h.s.RequestRefund(ctx, "user", o.ID, request, 200)
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("wanted interrupted writeback, got %v", err)
	}
	rid := stableKey("refund", o.ID, request)
	pending := h.get(o.ID)
	if pending.Refunds[rid].State != "hold_pending" || pending.due().IsZero() {
		t.Fatal("committed hold was left without durable recovery")
	}
	restarted, err := New(h.m, h.c, h.a)
	if err != nil {
		t.Fatal(err)
	}
	restarted.now = h.s.now
	h.s = restarted
	h.advance()
	h.work()
	held := h.get(o.ID).Refunds[rid]
	if held.HoldReceipt == "" || held.State != "held" || h.c.count("lookup") != 1 || h.a.refundCalls.Load() != 0 {
		t.Fatalf("recovery should only look up the hold, got %s", held.State)
	}
	h.work()
	h.work()
	if h.c.count("hold") != 1 || h.c.count("dispatch") != 1 || h.a.refundCalls.Load() != 1 {
		t.Fatal("resumed refund must dispatch exactly once")
	}
}

func TestRefundHoldRaceWithForegroundConfirmation(t *testing.T) {
	h := setup(t)
	o := h.paid()
	h.s.core = interruptedHold{Core: h.c, after: func() {
		h.advance()
		h.work()
		h.work()
	}}
	r, err := h.s.RequestRefund(context.Background(), "user", o.ID, "race_confirm_hold_0001", 200)
	if err != nil || r.State != "awaiting_evidence" || r.DispatchReceipt == "" {
		t.Fatalf("foreground overwrote worker outcome: %s %v", r.State, err)
	}
	h.work()
	if h.a.refundCalls.Load() != 1 || h.c.count("hold") != 1 || h.c.count("lookup") != 1 {
		t.Fatal("competing receipt caused repeat work or did not run")
	}
}

func TestRefundHoldReconcileRepairsMissingJob(t *testing.T) {
	h := setup(t)
	o := h.paid()
	ctx := context.Background()
	h.c.lose["hold"] = true
	r, err := h.s.RequestRefund(ctx, "user", o.ID, "legacy_missing_hold_01", 100)
	if err != nil {
		t.Fatal(err)
	}
	key := stableKey("lookup-hold", r.ID)
	if err = h.m.Mutate(ctx, o.ID, func(o *Order) error { delete(o.Jobs, key); return nil }); err != nil {
		t.Fatal(err)
	}
	if err = h.s.Reconcile(ctx, o.ID); err != nil {
		t.Fatal(err)
	}
	h.work()
	if got := h.get(o.ID).Refunds[r.ID]; got.State != "held" || got.HoldReceipt == "" || h.c.count("hold") != 1 || h.a.refundCalls.Load() != 0 {
		t.Fatal("reconciliation did not recover the original hold")
	}
}

type rejectedDispatch struct{ Core }

func (c rejectedDispatch) BeginRefundDispatch(_ context.Context, id int64, key, hold string) (Receipt, error) {
	return Receipt{ID: "dispatch_rejected", IntentID: id, Key: key, RequestHash: make([]byte, 32), State: Rejected, RejectionCode: "fixture_rejected"}, nil
}

func TestRefundRejectedDispatchNeedsReview(t *testing.T) {
	h := setup(t)
	o := h.paid()
	h.s.core = rejectedDispatch{h.c}
	r, err := h.s.RequestRefund(context.Background(), "user", o.ID, "rejected_dispatch_0001", 100)
	if err != nil {
		t.Fatal(err)
	}
	h.work()
	got := h.get(o.ID)
	if got.State() != "review" || got.Refunds[r.ID].State != "held" || h.a.refundCalls.Load() != 0 || h.c.count("release") != 0 || !got.due().IsZero() {
		t.Fatalf("stopped refund incorrectly projected as %s", got.State())
	}
	for _, kind := range []string{"commit", "release", "external_refund"} {
		got.Jobs = map[string]Job{"rejected": {Kind: kind, State: "rejected", RefundID: r.ID}}
		if got.State() != "review" {
			t.Fatal("hidden rejected settlement", kind)
		}
	}
	got.Jobs = map[string]Job{"reject": {Kind: "lookup_hold", State: "rejected", RefundID: r.ID}}
	got.Refunds[r.ID] = Refund{ID: r.ID, State: "rejected"}
	if got.State() != "credited" {
		t.Fatal("a rejected hold never froze funds")
	}
}

func TestDueOrdersSkipLeasedSiblings(t *testing.T) {
	h := setup(t)
	now := h.s.now()
	expiry := now.Add(30 * time.Second)
	h.m.orders["a"] = Order{Jobs: map[string]Job{
		"first":  {State: "running", LeaseUntil: expiry, NextAttempt: now.Add(-time.Second)},
		"second": {State: "pending", NextAttempt: now},
	}}
	h.m.orders["b"] = Order{Jobs: map[string]Job{"job": {State: "pending", NextAttempt: now}}}
	for _, tc := range []struct {
		at   time.Time
		want string
	}{{now, "b"}, {expiry, "a"}} {
		got, err := h.m.DueOrders(context.Background(), tc.at, 1)
		if err != nil || len(got) != 1 || got[0] != tc.want {
			t.Fatalf("wanted %s in only slot, got %v (%v)", tc.want, got, err)
		}
	}
}
