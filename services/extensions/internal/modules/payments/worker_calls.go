package payments

import (
	"context"
	"errors"
	"time"
)

type jobResult struct {
	receipt  *Receipt
	checkout Checkout
	refund   RefundResult
}

// All remote calls run outside the order transaction under one deadline.
func (s *Service) executeJob(ctx context.Context, claim *jobClaim) (jobResult, error) {
	ctx, cancel := context.WithTimeout(ctx, 8*time.Second)
	defer cancel()
	j, o, a := claim.job, claim.order, claim.adapter
	switch j.Kind {
	case "refund_lookup":
		return jobResult{}, s.reconcile(ctx, o, a, j.RefundID)
	case "checkout":
		if j.Attempts > 1 {
			window := a.ReplayWindow(j.Kind)
			if window <= 0 || claim.started.Sub(j.FirstAttempt) >= window {
				return jobResult{}, ErrUnsupported
			}
		}
		checkout, err := a.Checkout(ctx, o, j.Key)
		if err == nil && (!validID(checkout.ID) || checkout.URL == "" || checkout.PaymentID != "" && !validID(checkout.PaymentID)) {
			return jobResult{}, ErrConflict
		}
		return jobResult{checkout: checkout}, err
	case "refund_submit":
		return s.submitRefund(ctx, claim)
	default:
		return s.executeCoreJob(ctx, claim)
	}
}

func (s *Service) submitRefund(ctx context.Context, claim *jobClaim) (jobResult, error) {
	j, o := claim.job, claim.order
	// Ambiguous refunds are recovered by lookup, never by a second POST.
	if j.Attempts > 1 {
		return jobResult{}, ErrUnsupported
	}
	r := o.Refunds[j.RefundID]
	if r.DispatchReceipt == "" {
		// Legacy queues predate dispatch registration. A rejection is a valid
		// Core receipt but does not authorize a provider call.
		receipt, err := s.core.BeginRefundDispatch(ctx, o.Intent.ID, j.Key, r.HoldReceipt)
		if err == nil && (!receiptMatches(receipt, o.Intent.ID, j.Key, RefundHeld) || receipt.State != RefundHeld) {
			err = ErrConflict
		}
		if err != nil {
			return jobResult{}, refundBeforeDispatch{err}
		}
	}
	refund, err := claim.adapter.Refund(ctx, o, r, j.Key)
	if err == nil && refund.ID != "" && !validID(refund.ID) {
		return jobResult{}, ErrConflict
	}
	return jobResult{refund: refund}, err
}

func (s *Service) executeCoreJob(ctx context.Context, claim *jobClaim) (jobResult, error) {
	j, o := claim.job, claim.order
	intent, key := o.Intent.ID, j.Key
	r := o.Refunds[j.RefundID]
	var expected string
	switch j.Kind {
	case "lookup_hold":
		key, expected = r.HoldKey, RefundHeld
	case "refund_dispatch":
		expected = RefundHeld
	case "credit":
		expected = CreditApplied
	case "commit":
		expected = RefundCommitted
	case "release":
		expected = RefundReleased
	case "external_refund":
		expected = ExternalRefundApplied
	default:
		return jobResult{}, ErrInvalid
	}

	// A lost ACK is ambiguous. Only a confirmed absence permits a fresh
	// operation. Hold recovery is always read-only, including on NotFound.
	var receipt Receipt
	var err error
	if j.Kind == "lookup_hold" || j.Attempts > 1 {
		receipt, err = s.core.Receipt(ctx, intent, key)
	}
	if j.Kind != "lookup_hold" && (j.Attempts == 1 || errors.Is(err, ErrNotFound)) {
		if j.Kind == "refund_dispatch" {
			receipt, err = s.core.BeginRefundDispatch(ctx, intent, key, r.HoldReceipt)
		} else {
			receipt, err = s.settleJob(ctx, claim)
		}
	}
	if err != nil {
		return jobResult{}, err
	}
	if !receiptMatches(receipt, intent, key, expected) {
		return jobResult{}, ErrConflict
	}
	return jobResult{receipt: &receipt}, nil
}

func (s *Service) settleJob(ctx context.Context, claim *jobClaim) (Receipt, error) {
	j, o := &claim.job, claim.order
	intent := o.Intent.ID
	proof, err := s.acceptedEvidence(ctx, intent, j.Evidence)
	if err != nil {
		return Receipt{}, err
	}
	// Old jobs may lack the accepted proof ID. Persist the upgrade under
	// the same lease before retrying the immutable Core operation.
	if proof.AcceptedProofID != j.Evidence.AcceptedProofID {
		err = s.store.Mutate(ctx, o.ID, func(current *Order) error {
			saved := current.Jobs[j.Key]
			if saved.Lease != j.Lease {
				return ErrConflict
			}
			if strongerProof(saved.Evidence, proof) {
				saved.Evidence = proof
				current.Jobs[j.Key] = saved
			}
			return nil
		})
		if err != nil {
			return Receipt{}, err
		}
		j.Evidence = proof
	}
	switch j.Kind {
	case "credit":
		return s.core.Credit(ctx, intent, j.Key, proof)
	case "commit":
		return s.core.Commit(ctx, intent, j.Key, o.Refunds[j.RefundID].HoldReceipt, proof)
	case "release":
		return s.core.Release(ctx, intent, j.Key, o.Refunds[j.RefundID].HoldReceipt, proof)
	case "external_refund":
		return s.core.ExternalRefund(ctx, intent, j.Key, proof)
	default:
		return Receipt{}, ErrInvalid
	}
}

func (s *Service) acceptedEvidence(ctx context.Context, intent int64, e Evidence) (Evidence, error) {
	if e.Source != "webhook" || len(e.Payload) == 0 {
		return Evidence{}, ErrEvidence
	}
	if e.AcceptedProofID != "" {
		return e, nil
	}
	proof, err := s.core.LookupProof(ctx, intent, e)
	if errors.Is(err, ErrNotFound) {
		return Evidence{}, ErrEvidence
	}
	if err != nil {
		return Evidence{}, err
	}
	if !proofMatches(proof, intent, e) {
		return Evidence{}, ErrConflict
	}
	e.AcceptedProofID = proof.ID
	return e, nil
}
