// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
// Package gitstorefunds is a bounded RPC adapter. Core alone holds funds,
// chooses the commission policy and verifies external provider proofs.
package gitstorefunds

import (
	"bytes"
	"context"
	"encoding/json"
	"io"

	"github.com/LIghtJUNction/gitstore"
	pb "github.com/TokenNotIncluded/lmm-api/extensions/internal/corepb"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
)

type Core interface {
	QuoteGitStore(context.Context, string, *pb.GitStoreCommandRequest) (*pb.GitStoreJsonResponse, error)
	AuthorizeGitStore(context.Context, string, *pb.GitStoreCommandRequest) (*pb.GitStoreJsonResponse, error)
	CompleteGitStore(context.Context, *pb.GitStoreCompleteRequest) (*pb.GitStoreJsonResponse, error)
	QueryGitStore(context.Context, *pb.GitStoreCommandRequest) (*pb.GitStoreJsonResponse, error)
	GetGitStoreMerchant(context.Context, string, *pb.GitStoreMerchantReadRequest) (*pb.GitStoreJsonResponse, error)
	ConfigureGitStoreMerchant(context.Context, string, *pb.GitStoreMerchantRequest) (*pb.GitStoreJsonResponse, error)
	GetGitStorePaymentMethods(context.Context, string, *pb.GitStorePaymentMethodsRequest) (*pb.GitStoreJsonResponse, error)
	AdmitGitStoreEpay(context.Context, *pb.GitStoreEpayRequest) (*pb.GitStoreJsonResponse, error)
}

type Bridge struct{ core Core }

func New(core Core) *Bridge { return &Bridge{core: core} }

func command(order gitstore.FrozenOrder) (*pb.GitStoreCommandRequest, error) {
	raw, err := json.Marshal(order)
	if err != nil || len(raw) > 16384 {
		return nil, gitstore.ErrInvalid
	}
	return &pb.GitStoreCommandRequest{ProtocolMajor: 1, CommandJson: raw}, nil
}

func decode(response *pb.GitStoreJsonResponse, err error, target any) error {
	if err != nil {
		return rpcError(err)
	}
	if response == nil || len(response.GetResultJson()) == 0 || len(response.GetResultJson()) > 64<<10 {
		return gitstore.ErrPaymentUnavailable
	}
	reader := json.NewDecoder(bytes.NewReader(response.GetResultJson()))
	reader.DisallowUnknownFields()
	if reader.Decode(target) != nil || reader.Decode(new(any)) != io.EOF {
		return gitstore.ErrPaymentUnavailable
	}
	return nil
}

func rpcError(err error) error {
	switch status.Code(err) {
	case codes.Unauthenticated:
		return gitstore.ErrUnauthorized
	case codes.PermissionDenied:
		return gitstore.ErrForbidden
	case codes.InvalidArgument:
		return gitstore.ErrInvalid
	case codes.AlreadyExists, codes.Aborted:
		return gitstore.ErrConflict
	case codes.NotFound:
		return gitstore.ErrNotFound
	default:
		return gitstore.ErrPaymentUnavailable
	}
}

func (b *Bridge) Quote(ctx context.Context, actor gitstore.Actor, order gitstore.FrozenOrder) (gitstore.PaymentQuote, error) {
	var result gitstore.PaymentQuote
	if b == nil || b.core == nil {
		return result, gitstore.ErrPaymentUnavailable
	}
	if actor.ID <= 0 || actor.ID != order.BuyerID || actor.Credential == "" {
		return result, gitstore.ErrUnauthorized
	}
	in, err := command(order)
	if err != nil {
		return result, err
	}
	response, err := b.core.QuoteGitStore(ctx, actor.Credential, in)
	err = decode(response, err, &result)
	return result, err
}

func (b *Bridge) Authorize(ctx context.Context, actor gitstore.Actor, order gitstore.FrozenOrder) (gitstore.PaymentReceipt, error) {
	var result gitstore.PaymentReceipt
	if b == nil || b.core == nil {
		return result, gitstore.ErrPaymentUnavailable
	}
	if actor.ID <= 0 || actor.ID != order.BuyerID || actor.Credential == "" {
		return result, gitstore.ErrUnauthorized
	}
	in, err := command(order)
	if err != nil {
		return result, err
	}
	response, err := b.core.AuthorizeGitStore(ctx, actor.Credential, in)
	err = decode(response, err, &result)
	return result, err
}

func (b *Bridge) Complete(ctx context.Context, order gitstore.FrozenOrder, payment gitstore.PaymentReceipt, deliveryRef string) (gitstore.PaymentReceipt, error) {
	var result gitstore.PaymentReceipt
	if b == nil || b.core == nil {
		return result, gitstore.ErrPaymentUnavailable
	}
	in, err := command(order)
	if err != nil {
		return result, err
	}
	response, err := b.core.CompleteGitStore(ctx, &pb.GitStoreCompleteRequest{
		ProtocolMajor: 1, CommandJson: in.CommandJson,
		PaymentReference: payment.Reference, PaymentCommandHash: payment.CommandHash,
		DeliveryReference: deliveryRef,
	})
	err = decode(response, err, &result)
	return result, err
}

// Query reads only the original Core grant. A timeout or missing grant is still
// unknown and never becomes another authorization or a replacement charge.
func (b *Bridge) Query(ctx context.Context, order gitstore.FrozenOrder) (gitstore.PaymentReceipt, error) {
	var result gitstore.PaymentReceipt
	if b == nil || b.core == nil {
		return result, gitstore.ErrPaymentUnavailable
	}
	in, err := command(order)
	if err != nil {
		return result, err
	}
	response, err := b.core.QueryGitStore(ctx, in)
	err = decode(response, err, &result)
	return result, err
}

func (b *Bridge) Methods(ctx context.Context, actor gitstore.Actor, sellerID int64) ([]gitstore.PaymentMethod, error) {
	if b == nil || b.core == nil {
		return []gitstore.PaymentMethod{}, nil
	}
	if actor.ID <= 0 || actor.Credential == "" || sellerID <= 0 {
		return nil, gitstore.ErrUnauthorized
	}
	var result struct {
		Methods []gitstore.PaymentMethod `json:"payment_methods"`
	}
	response, err := b.core.GetGitStorePaymentMethods(ctx, actor.Credential, &pb.GitStorePaymentMethodsRequest{ProtocolMajor: 1, SellerId: sellerID})
	if err = decode(response, err, &result); err != nil {
		return nil, err
	}
	if result.Methods == nil {
		result.Methods = []gitstore.PaymentMethod{}
	}
	return result.Methods, nil
}

// Merchant is an explicit public projection; no field can carry secret keys.
type Merchant struct {
	Revision        int64  `json:"revision"`
	Enabled         bool   `json:"enabled"`
	MerchantID      string `json:"merchant_id"`
	Endpoint        string `json:"endpoint"`
	PaymentType     string `json:"payment_type"`
	Currency        string `json:"currency"`
	CreditsPerMinor int64  `json:"credits_per_minor"`
	MaxOrderCredits int64  `json:"max_order_credits"`
	KeyConfigured   bool   `json:"key_configured"`
	FeeAuthorized   bool   `json:"fee_authorized"`
	FeeBasisPoints  int64  `json:"fee_basis_points"`
	PaymentMethod   string `json:"payment_method"`
}

func (b *Bridge) Merchant(ctx context.Context, credential string) (Merchant, error) {
	var result Merchant
	if b == nil || b.core == nil {
		return result, gitstore.ErrPaymentUnavailable
	}
	response, err := b.core.GetGitStoreMerchant(ctx, credential, &pb.GitStoreMerchantReadRequest{ProtocolMajor: 1})
	err = decode(response, err, &result)
	return result, err
}

func (b *Bridge) ConfigureMerchant(ctx context.Context, credential string, raw []byte) (Merchant, error) {
	var result Merchant
	if b == nil || b.core == nil {
		return result, gitstore.ErrPaymentUnavailable
	}
	if len(raw) == 0 || len(raw) > 16384 {
		return result, gitstore.ErrInvalid
	}
	response, err := b.core.ConfigureGitStoreMerchant(ctx, credential, &pb.GitStoreMerchantRequest{ProtocolMajor: 1, ConfigurationJson: raw})
	err = decode(response, err, &result)
	return result, err
}

func (b *Bridge) AdmitEpay(ctx context.Context, orderID string, payload, signature []byte) (gitstore.PaymentReceipt, error) {
	var result gitstore.PaymentReceipt
	if b == nil || b.core == nil {
		return result, gitstore.ErrPaymentUnavailable
	}
	if len(orderID) != 64 || len(payload) == 0 || len(payload) > 32768 || len(signature) == 0 || len(signature) > 2048 {
		return result, gitstore.ErrInvalid
	}
	response, err := b.core.AdmitGitStoreEpay(ctx, &pb.GitStoreEpayRequest{
		ProtocolMajor: 1, OrderId: orderID, SignedPayload: payload, Signature: signature,
	})
	err = decode(response, err, &result)
	if err == nil && result.OrderID != orderID {
		err = gitstore.ErrConflict
	}
	return result, err
}
