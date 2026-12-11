package payments

import (
	"context"
	"testing"
	"time"
)

func TestLateCreditCannotCompleteReplacementLease(t *testing.T) {
	ctx := context.Background()
	h := setup(t)
	o := h.create("late_credit_lease_0001")
	h.work()
	h.send(h.event(o, "evt_late_credit", Paid, 1000))
	if err := h.s.Drain(ctx, 100); err != nil {
		t.Fatal(err)
	}

	h.c.creditStarted = make(chan struct{}, 1)
	h.c.creditGate = make(chan struct{})
	done := make(chan error, 1)
	go func() { done <- h.s.Step(ctx, o.ID) }()
	select {
	case <-h.c.creditStarted:
	case <-time.After(5 * time.Second):
		close(h.c.creditGate)
		t.Fatal("credit did not start")
	}
	h.advance()
	claim, err := h.s.claimJob(ctx, o.ID)
	close(h.c.creditGate)
	if stepErr := <-done; stepErr != nil {
		t.Fatal(stepErr)
	}
	if err != nil || claim.job.Kind != "credit" || claim.job.Lease == "" {
		t.Fatalf("replacement claim: %v, %v", claim.job.Kind, err)
	}
	current := h.get(o.ID)
	j := current.Jobs[claim.job.Key]
	if current.Credited() || j.State != "running" || j.Lease != claim.job.Lease {
		t.Fatal("late worker overwrote a newer lease")
	}
	h.advance()
	h.work()
	if !h.get(o.ID).Credited() || h.c.count("credit") != 1 || h.c.count("lookup") != 1 {
		t.Fatal("recovery must reuse the first receipt without crediting again")
	}
}

func TestWorkerSkipsObsoleteHoldsInKeyOrder(t *testing.T) {
	h := setup(t)
	o := h.paid()
	ctx := context.Background()
	if err := h.m.Mutate(ctx, o.ID, func(o *Order) error {
		for _, key := range []string{"c", "b", "a"} {
			o.Refunds[key] = Refund{ID: key, HoldKey: "hold_" + key, State: "hold_pending"}
			o.Jobs[key] = Job{Key: key, Kind: "lookup_hold", State: "pending", RefundID: key}
		}
		o.Refunds["a"] = Refund{ID: "a", State: "released"}
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if err := h.s.Step(ctx, o.ID); err != nil {
		t.Fatal(err)
	}
	jobs := h.get(o.ID).Jobs
	if jobs["a"].State != "done" || jobs["a"].Attempts != 0 || jobs["b"].Attempts != 1 || jobs["c"].Attempts != 0 || h.c.count("lookup") != 1 {
		t.Fatal("expected to retire a and attempt only b")
	}
}

func TestLegacyRefundRequiresHeldDispatchReceipt(t *testing.T) {
	for _, tc := range []struct {
		state        string
		wantCalls    int64
		wantJob      string
		wantDispatch string
	}{
		{Rejected, 0, "review", ""},
		{RefundHeld, 1, "done", DispatchResponded},
	} {
		t.Run(tc.state, func(t *testing.T) {
			ctx := context.Background()
			h := setup(t)
			o := h.paid()
			const key = "legacy_refund_dispatch"
			if tc.state == Rejected {
				h.c.receipts[key] = Receipt{ID: "denied", IntentID: o.Intent.ID, Key: key, State: Rejected, RejectionCode: "rejected", RequestHash: make([]byte, 32)}
			}
			if err := h.m.Mutate(ctx, o.ID, func(o *Order) error {
				o.Refunds["r"] = Refund{ID: "r", State: "held", HoldReceipt: "hold"}
				o.Jobs[key] = Job{Key: key, State: "pending", Kind: "refund_submit", RefundID: "r"}
				return nil
			}); err != nil {
				t.Fatal(err)
			}
			for range 2 {
				if err := h.s.Step(ctx, o.ID); err != nil {
					t.Fatal(err)
				}
			}
			got := h.get(o.ID)
			calls, job, dispatch := h.a.refundCalls.Load(), got.Jobs[key].State, got.Refunds["r"].Dispatch
			if h.c.count("dispatch") != 1 || calls != tc.wantCalls || job != tc.wantJob || dispatch != tc.wantDispatch {
				t.Fatalf("provider calls=%d job=%s dispatch=%s", calls, job, dispatch)
			}
		})
	}
}
