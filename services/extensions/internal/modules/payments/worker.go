package payments

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"sort"
	"time"
)

// Work drains at most limit events, then steps at most limit due orders.
// Scheduling belongs to the host.
// @mark extensions.recovery role=handler
func (s *Service) Work(ctx context.Context, limit int) error {
	if limit < 1 || limit > 100 {
		return ErrInvalid
	}
	if err := s.Drain(ctx, limit); err != nil {
		return err
	}
	ids, err := s.store.DueOrders(ctx, s.now(), limit)
	if err != nil {
		return err
	}
	for _, id := range ids {
		if err = s.Step(ctx, id); err != nil {
			return err
		}
	}
	return nil
}

type jobClaim struct {
	job     Job
	order   Order
	adapter Adapter
	started time.Time
}

// Step commits a lease before making any remote call. Only its owner may
// apply the result, and only a committed dispatch can trigger a provider POST.
func (s *Service) Step(ctx context.Context, id string) error {
	claim, err := s.claimJob(ctx, id)
	if err != nil || claim.job.Key == "" {
		return err
	}
	result, callErr := s.executeJob(ctx, &claim)
	var dispatch bool
	err = s.store.Mutate(ctx, id, func(o *Order) error {
		j := o.Jobs[claim.job.Key]
		if j.Lease != claim.job.Lease {
			return nil // A newer worker or a foreground request won.
		}
		j.clearLease()
		if callErr != nil {
			o.failJob(&j, claim.job, callErr, s.now())
		} else if err := o.completeJob(&j, result, s.now()); err != nil {
			return err
		}
		o.Jobs[j.Key] = j
		dispatch = claim.job.Kind == "refund_dispatch" && j.Kind == "refund_submit"
		return nil
	})
	if err != nil || !dispatch {
		return err
	}
	return s.Step(ctx, id)
}

func priority(kind string) int {
	switch kind {
	case "external_refund":
		return 0
	case "commit", "release", "lookup_hold", "refund_dispatch":
		return 1
	case "credit":
		return 2
	case "checkout":
		return 3
	case "refund_lookup":
		return 5
	default:
		return 4
	}
}

func (o *Order) readyJobs(now time.Time) []string {
	keys := make([]string, 0, len(o.Jobs))
	for key, j := range o.Jobs {
		if j.State == "running" && j.LeaseUntil.After(now) {
			return nil // One active lease serializes the whole order.
		}
		if j.active() && !j.NextAttempt.After(now) {
			keys = append(keys, key)
		}
	}
	sort.Slice(keys, func(i, j int) bool {
		a, b := priority(o.Jobs[keys[i]].Kind), priority(o.Jobs[keys[j]].Kind)
		if a != b {
			return a < b
		}
		return keys[i] < keys[j]
	})
	return keys
}

func (s *Service) claimJob(ctx context.Context, id string) (jobClaim, error) {
	var claim jobClaim
	var token [16]byte
	if _, err := rand.Read(token[:]); err != nil {
		return claim, err
	}
	now := s.now()
	err := s.store.Mutate(ctx, id, func(o *Order) error {
		for _, key := range o.readyJobs(now) {
			j := o.Jobs[key]
			adapter, ready, err := s.prepareJob(o, &j, now)
			if err != nil {
				return err
			}
			if !ready {
				o.Jobs[key] = j
				continue
			}
			j.State = "running"
			j.Lease = hex.EncodeToString(token[:])
			j.LeaseUntil = now.Add(30 * time.Second)
			j.Attempts++
			if j.FirstAttempt.IsZero() {
				j.FirstAttempt = now
			}
			o.Jobs[key] = j
			claim = jobClaim{job: j, order: *o, adapter: adapter, started: now}
			break
		}
		return nil
	})
	return claim, err
}

func (j *Job) clearLease() {
	j.Lease = ""
	j.LeaseUntil = time.Time{}
}

// prepareJob retires obsolete work before it can consume an attempt. Core
// settlement and receipt recovery can proceed with no live provider adapter.
func (s *Service) prepareJob(o *Order, j *Job, now time.Time) (Adapter, bool, error) {
	r := o.Refunds[j.RefundID]
	switch {
	case j.Kind == "credit" && o.RefundFence:
		j.State = "fenced"
	case j.Kind == "lookup_hold" && !r.awaitingHold(),
		j.Kind == "refund_lookup" && r.terminal():
		j.State = "done"
	case j.Kind == "refund_submit" && r.HoldReceipt == "":
		return nil, false, ErrConflict
	case j.Kind == "refund_submit" && (r.ProviderState == RefundSucceeded || r.ProviderState == RefundFailed):
		j.State = "done"
	case j.Kind == "checkout" || j.Kind == "refund_submit" || j.Kind == "refund_lookup":
		a, err := s.orderAdapter(*o)
		if err != nil {
			j.State = "pending"
			if errors.Is(err, ErrConflict) {
				j.State = "review"
			}
			j.ErrorCode = errorCode(err)
			j.NextAttempt = now.Add(time.Minute)
			break
		}
		// Persist UNKNOWN with the lease, before provider IO. A crash cannot
		// safely be distinguished from a lost provider response.
		// @mark payments.refund-dispatch role=implementation
		if j.Kind == "refund_submit" && r.Dispatch != DispatchResponded {
			r.Dispatch = DispatchUnknown
			o.Refunds[r.ID] = r
		}
		return a, true, nil
	default:
		return nil, true, nil
	}
	j.clearLease()
	return nil, false, nil
}

func (o *Order) failJob(j *Job, sent Job, callErr error, now time.Time) {
	// A signed callback may arrive while an unsigned observation is in
	// flight. Keep the stronger evidence and retry; do not lose it when
	// the older observation fails closed at the core bridge.
	if strongerProof(sent.Evidence, j.Evidence) {
		j.State = "pending"
		j.ErrorCode = ""
		j.NextAttempt = now
		return
	}
	var before refundBeforeDispatch
	if sent.Kind == "refund_submit" && sent.Attempts == 1 && errors.As(callErr, &before) {
		// Only a locally known pre-POST failure can reset this claim.
		// A crashed worker or an error after POST never reaches here.
		j.Attempts = 0
		j.FirstAttempt = time.Time{}
		r := o.Refunds[j.RefundID]
		r.Dispatch = ""
		o.Refunds[r.ID] = r
	}
	if sent.Kind == "refund_submit" && o.Refunds[j.RefundID].Dispatch == DispatchUnknown {
		enqueueRefundLookup(o, j.RefundID, now)
	}
	j.State = "pending"
	j.ErrorCode = errorCode(callErr)
	delay := time.Second * time.Duration(1<<min(j.Attempts, 8))
	j.NextAttempt = now.Add(delay)
	if errors.Is(callErr, ErrConflict) || errors.Is(callErr, ErrInvalid) || errors.Is(callErr, ErrEvidence) || errors.Is(callErr, ErrUnsupported) {
		j.State = "review"
	}
	if j.Kind == "refund_lookup" && errors.Is(callErr, ErrEvidence) {
		j.State = "pending"
	}
	if j.Kind == "refund_lookup" && delay < time.Minute {
		j.NextAttempt = now.Add(time.Minute)
	}
}

func (o *Order) completeJob(j *Job, result jobResult, now time.Time) error {
	j.State = "done"
	j.ErrorCode = ""
	if result.receipt != nil {
		j.Receipt = result.receipt
		if j.Receipt.State == Rejected {
			j.State = "rejected"
			switch j.Kind {
			case "credit":
				o.CreditState = "rejected"
			case "lookup_hold":
				r := o.Refunds[j.RefundID]
				r.State = "rejected"
				o.Refunds[r.ID] = r
			}
			return nil
		}
	}
	switch j.Kind {
	case "refund_lookup":
		// An authenticated observation does not settle the hold. Poll until
		// signed evidence has driven the original Core operation to finality.
		j.State = "pending"
		j.NextAttempt = now.Add(time.Minute)
	case "refund_dispatch":
		r := o.Refunds[j.RefundID]
		r.DispatchReceipt = j.Receipt.ID
		o.Refunds[r.ID] = r
		// Core ACK and queue transition commit before any provider call.
		// Keep the same operation key when converting registration to IO.
		j.Kind = "refund_submit"
		j.State = "pending"
		j.Attempts = 0
		j.FirstAttempt = time.Time{}
		j.NextAttempt = now
		j.Receipt = nil
	case "checkout":
		checkout := result.checkout
		if o.PaymentID != "" && checkout.PaymentID != "" && o.PaymentID != checkout.PaymentID {
			return ErrConflict
		}
		o.Checkout = checkout
		if checkout.PaymentID != "" {
			o.PaymentID = checkout.PaymentID
		}
	case "credit":
		o.CreditState = "confirmed"
		o.CreditReceipt = j.Receipt.ID
	case "lookup_hold":
		r := o.Refunds[j.RefundID]
		if r.awaitingHold() {
			acceptHold(o, &r, *j.Receipt, now)
			o.Refunds[r.ID] = r
		}
	case "refund_submit":
		refund := result.refund
		r := o.Refunds[j.RefundID]
		if r.ProviderID != "" && refund.ID != "" && r.ProviderID != refund.ID {
			return ErrConflict
		}
		if refund.ID != "" {
			r.ProviderID = refund.ID
		}
		if r.State == "held" {
			r.State = "awaiting_evidence"
		}
		r.Dispatch = DispatchResponded
		o.Refunds[r.ID] = r
		enqueueRefundLookup(o, r.ID, now)
	case "commit", "external_refund":
		r := o.Refunds[j.RefundID]
		r.State = "committed"
		o.Refunds[r.ID] = r
	case "release":
		r := o.Refunds[j.RefundID]
		r.State = "released"
		o.Refunds[r.ID] = r
		// A confirmed Core release can free a competing refund's capacity.
		// Persist its original settlement retry with this receipt so the host
		// worker also recovers it after a crash, without another provider POST.
		resumeRefundSettlements(o, now)
	}
	return nil
}

func enqueueRefundLookup(o *Order, refundID string, now time.Time) {
	enqueue(o, Job{Key: stableKey("refund-lookup", refundID), Kind: "refund_lookup", RefundID: refundID}, now.Add(time.Minute))
}
