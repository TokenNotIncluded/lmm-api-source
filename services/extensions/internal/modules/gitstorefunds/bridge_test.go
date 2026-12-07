// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package gitstorefunds

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"strings"
	"testing"

	"github.com/LIghtJUNction/gitstore"
	pb "github.com/TokenNotIncluded/lmm-api/extensions/internal/corepb"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/proto"
)

type bridgeCall struct {
	method     string
	credential string
	request    proto.Message
}

type bridgeCoreStub struct {
	calls   []bridgeCall
	replies map[string]*pb.GitStoreJsonResponse
	faults  map[string]error
}

func (s *bridgeCoreStub) invoke(method, credential string, request proto.Message) (*pb.GitStoreJsonResponse, error) {
	s.calls = append(s.calls, bridgeCall{method: method, credential: credential, request: proto.Clone(request)})
	if err := s.faults[method]; err != nil {
		return nil, err
	}
	return s.replies[method], nil
}

func (s *bridgeCoreStub) QuoteGitStore(_ context.Context, user string, in *pb.GitStoreCommandRequest) (*pb.GitStoreJsonResponse, error) {
	return s.invoke("quote", user, in)
}
func (s *bridgeCoreStub) AuthorizeGitStore(_ context.Context, user string, in *pb.GitStoreCommandRequest) (*pb.GitStoreJsonResponse, error) {
	return s.invoke("authorize", user, in)
}
func (s *bridgeCoreStub) CompleteGitStore(_ context.Context, in *pb.GitStoreCompleteRequest) (*pb.GitStoreJsonResponse, error) {
	return s.invoke("complete", "", in)
}
func (s *bridgeCoreStub) QueryGitStore(_ context.Context, in *pb.GitStoreCommandRequest) (*pb.GitStoreJsonResponse, error) {
	return s.invoke("query", "", in)
}
func (s *bridgeCoreStub) GetGitStoreMerchant(_ context.Context, user string, in *pb.GitStoreMerchantReadRequest) (*pb.GitStoreJsonResponse, error) {
	return s.invoke("merchant", user, in)
}
func (s *bridgeCoreStub) ConfigureGitStoreMerchant(_ context.Context, user string, in *pb.GitStoreMerchantRequest) (*pb.GitStoreJsonResponse, error) {
	return s.invoke("configure", user, in)
}
func (s *bridgeCoreStub) GetGitStorePaymentMethods(_ context.Context, user string, in *pb.GitStorePaymentMethodsRequest) (*pb.GitStoreJsonResponse, error) {
	return s.invoke("methods", user, in)
}
func (s *bridgeCoreStub) AdmitGitStoreEpay(_ context.Context, in *pb.GitStoreEpayRequest) (*pb.GitStoreJsonResponse, error) {
	return s.invoke("admit", "", in)
}

func bridgeJSON(t *testing.T, value any) []byte {
	t.Helper()
	raw, err := json.Marshal(value)
	if err != nil {
		t.Fatal(err)
	}
	return raw
}

func bridgeOrder() gitstore.FrozenOrder {
	return gitstore.FrozenOrder{
		ID: strings.Repeat("a", 64), ProductID: strings.Repeat("b", 64),
		ProductTitle: "Digital <bundle>", SellerID: 41, BuyerID: 42, Quantity: 2,
		Total: gitstore.Price{Amount: 500, Unit: "credits"}, PaymentMethod: "seller_epay",
		FeeAmount: 25, SellerAmount: 475, QuoteReference: strings.Repeat("c", 64),
		CreatedAt: 1796688000,
	}
}

func bridgeReceipt(order gitstore.FrozenOrder) gitstore.PaymentReceipt {
	return gitstore.PaymentReceipt{
		OrderID: order.ID, Amount: order.Total.Amount, Unit: order.Total.Unit,
		Outcome: "succeeded", Reference: "gitstore:payment:" + order.ID,
		CommandHash: strings.Repeat("d", 64), FeeAmount: order.FeeAmount, SellerAmount: order.SellerAmount,
	}
}

func TestQuoteAndAuthorizeBindCurrentBuyerAndPreserveFinancialQuote(t *testing.T) {
	ctx := context.Background()
	order := bridgeOrder()
	quoted := gitstore.PaymentQuote{FeeAmount: 25, SellerAmount: 475, Reference: order.QuoteReference, ExpiresAt: order.CreatedAt + 300, ProviderAmountMinor: 123, ProviderCurrency: "CNY"}
	receipt := bridgeReceipt(order)
	core := &bridgeCoreStub{replies: map[string]*pb.GitStoreJsonResponse{
		"quote":     {ResultJson: bridgeJSON(t, quoted)},
		"authorize": {ResultJson: bridgeJSON(t, receipt)},
	}}
	bridge := New(core)
	buyer := gitstore.Actor{ID: order.BuyerID, Recipient: "server-profile-recipient", Credential: "current-session-before-review"}
	quote, err := bridge.Quote(ctx, buyer, order)
	if err != nil || quote != quoted {
		t.Fatalf("quote lost authoritative fee or native provider charge: %+v %v", quote, err)
	}
	buyer.Credential = "current-session-after-review"
	paid, err := bridge.Authorize(ctx, buyer, order)
	if err != nil || paid != receipt {
		t.Fatalf("authorization response changed: %+v %v", paid, err)
	}
	if len(core.calls) != 2 || core.calls[0].credential != "current-session-before-review" || core.calls[1].credential != buyer.Credential {
		t.Fatal("bridge reused a stale credential or substituted service authority")
	}
	exact := bridgeJSON(t, order)
	for _, call := range core.calls {
		request := call.request.(*pb.GitStoreCommandRequest)
		if request.ProtocolMajor != 1 || !bytes.Equal(request.CommandJson, exact) || bytes.Contains(request.CommandJson, []byte(call.credential)) || bytes.Contains(request.CommandJson, []byte(buyer.Recipient)) {
			t.Fatal("frozen command changed or absorbed authentication material")
		}
	}
	for _, invalid := range []gitstore.Actor{{ID: order.SellerID, Credential: buyer.Credential}, {Credential: buyer.Credential}, {ID: order.BuyerID}} {
		before := len(core.calls)
		if _, err := bridge.Quote(ctx, invalid, order); !errors.Is(err, gitstore.ErrUnauthorized) {
			t.Fatalf("invalid quote actor: %v", err)
		}
		if _, err := bridge.Authorize(ctx, invalid, order); !errors.Is(err, gitstore.ErrUnauthorized) {
			t.Fatalf("invalid payment actor: %v", err)
		}
		if len(core.calls) != before {
			t.Fatal("an invalid actor reached the financial Core")
		}
	}
}

func TestRecoveryAndCompletionCarryOnlyOriginalCommandAndGrant(t *testing.T) {
	ctx := context.Background()
	order := bridgeOrder()
	grant := bridgeReceipt(order)
	settled := grant
	settled.Reference = "gitstore:journal:119"
	delivery := strings.Repeat("e", 64)
	core := &bridgeCoreStub{replies: map[string]*pb.GitStoreJsonResponse{
		"query":    {ResultJson: bridgeJSON(t, grant)},
		"complete": {ResultJson: bridgeJSON(t, settled)},
	}, faults: map[string]error{}}
	bridge := New(core)
	for attempt := 0; attempt < 2; attempt++ {
		queried, err := bridge.Query(ctx, order)
		if err != nil || queried != grant {
			t.Fatalf("query changed the original grant: %+v %v", queried, err)
		}
		completed, err := bridge.Complete(ctx, order, grant, delivery)
		if err != nil || completed != settled {
			t.Fatalf("completion result changed: %+v %v", completed, err)
		}
	}
	core.faults["query"] = status.Error(codes.NotFound, "no accepted command yet")
	missing, err := bridge.Query(ctx, order)
	if !errors.Is(err, gitstore.ErrNotFound) || missing.Outcome != "" {
		t.Fatal("missing authorization was turned into a rejection or a grant")
	}
	core.faults["complete"] = status.Error(codes.DeadlineExceeded, "commit acknowledgment lost")
	unknown, err := bridge.Complete(ctx, order, grant, delivery)
	if !errors.Is(err, gitstore.ErrPaymentUnavailable) || unknown.Outcome != "" {
		t.Fatal("unknown settlement was turned into a final payment result")
	}
	exact := bridgeJSON(t, order)
	for _, call := range core.calls {
		if call.credential != "" {
			t.Fatal("background recovery retained a user credential")
		}
		switch call.method {
		case "query":
			request := call.request.(*pb.GitStoreCommandRequest)
			if request.ProtocolMajor != 1 || !bytes.Equal(request.CommandJson, exact) {
				t.Fatal("query did not read the exact frozen command")
			}
		case "complete":
			request := call.request.(*pb.GitStoreCompleteRequest)
			if request.ProtocolMajor != 1 || !bytes.Equal(request.CommandJson, exact) || request.PaymentReference != grant.Reference || request.PaymentCommandHash != grant.CommandHash || request.DeliveryReference != delivery {
				t.Fatal("completion selected a replacement grant or delivery")
			}
		default:
			t.Fatalf("recovery unexpectedly issued %s", call.method)
		}
	}
}

func TestMerchantProjectionRejectsUnknownSecretsAndPreservesSellerAuthority(t *testing.T) {
	ctx := context.Background()
	secret := "synthetic-merchant-key-never-return-to-browser"
	merchant := Merchant{Revision: 3, Enabled: true, MerchantID: "m42", Endpoint: "https://pay.example", PaymentType: "alipay", Currency: "CNY", CreditsPerMinor: 5, MaxOrderCredits: 10000, KeyConfigured: true, FeeAuthorized: true, FeeBasisPoints: 500, PaymentMethod: "seller_epay"}
	core := &bridgeCoreStub{replies: map[string]*pb.GitStoreJsonResponse{
		"merchant":  {ResultJson: bridgeJSON(t, merchant)},
		"configure": {ResultJson: bridgeJSON(t, merchant)},
	}}
	bridge := New(core)
	credential := "current-seller-session"
	public, err := bridge.Merchant(ctx, credential)
	if err != nil || public != merchant {
		t.Fatalf("public merchant settings changed: %+v %v", public, err)
	}
	raw := bridgeJSON(t, map[string]any{"expected_revision": 2, "enabled": true, "secret_key": secret, "authorize_fee": true, "accepted_fee_basis_points": 500})
	configured, err := bridge.ConfigureMerchant(ctx, credential, raw)
	if err != nil || configured != merchant {
		t.Fatalf("merchant update failed: %v", err)
	}
	read := core.calls[0].request.(*pb.GitStoreMerchantReadRequest)
	write := core.calls[1].request.(*pb.GitStoreMerchantRequest)
	if core.calls[0].credential != credential || core.calls[1].credential != credential || read.ProtocolMajor != 1 || write.ProtocolMajor != 1 || !bytes.Equal(write.ConfigurationJson, raw) {
		t.Fatal("merchant configuration lost current seller authority or changed signed consent")
	}
	for _, field := range []string{"secret_key", "encrypted_secret", "credentials"} {
		unexpected := bridgeJSON(t, map[string]any{"revision": 3, "key_configured": true, field: secret})
		core.replies["merchant"] = &pb.GitStoreJsonResponse{ResultJson: unexpected}
		core.replies["configure"] = &pb.GitStoreJsonResponse{ResultJson: unexpected}
		for _, operation := range []func() (Merchant, error){
			func() (Merchant, error) { return bridge.Merchant(ctx, credential) },
			func() (Merchant, error) { return bridge.ConfigureMerchant(ctx, credential, raw) },
		} {
			result, err := operation()
			if !errors.Is(err, gitstore.ErrPaymentUnavailable) {
				t.Fatalf("unknown private merchant field was accepted: %s", field)
			}
			encoded := bridgeJSON(t, result)
			if bytes.Contains(encoded, []byte(secret)) || bytes.Contains(encoded, []byte(field)) || strings.Contains(err.Error(), secret) {
				t.Fatal("merchant projection or error disclosed private Core data")
			}
		}
	}
}

func TestPaymentMethodsAndProviderProofKeepTheirExplicitBindings(t *testing.T) {
	ctx := context.Background()
	order := bridgeOrder()
	grant := bridgeReceipt(order)
	methods := []gitstore.PaymentMethod{{ID: "balance", Label: "Account balance", Kind: "balance"}, {ID: "seller_epay", Label: "Seller payment", Kind: "seller"}}
	core := &bridgeCoreStub{replies: map[string]*pb.GitStoreJsonResponse{
		"methods": {ResultJson: bridgeJSON(t, map[string]any{"payment_methods": methods})},
		"admit":   {ResultJson: bridgeJSON(t, grant)},
	}}
	bridge := New(core)
	buyer := gitstore.Actor{ID: order.BuyerID, Credential: "current-method-reader"}
	actual, err := bridge.Methods(ctx, buyer, order.SellerID)
	if err != nil || !bytes.Equal(bridgeJSON(t, actual), bridgeJSON(t, methods)) {
		t.Fatalf("host payment labels or kinds were changed: %v", err)
	}
	request := core.calls[0].request.(*pb.GitStorePaymentMethodsRequest)
	if request.ProtocolMajor != 1 || request.SellerId != order.SellerID || core.calls[0].credential != buyer.Credential {
		t.Fatal("payment methods used a different shop or account")
	}
	payload := []byte("out_trade_no=gitstore_" + order.ID + "&money=1.23&sign=provider-signature")
	signature := []byte("provider-signature")
	accepted, err := bridge.AdmitEpay(ctx, order.ID, payload, signature)
	if err != nil || accepted != grant {
		t.Fatalf("verified provider receipt changed: %v", err)
	}
	proof := core.calls[1].request.(*pb.GitStoreEpayRequest)
	if proof.ProtocolMajor != 1 || proof.OrderId != order.ID || !bytes.Equal(proof.SignedPayload, payload) || !bytes.Equal(proof.Signature, signature) || core.calls[1].credential != "" {
		t.Fatal("callback proof or order binding changed before Core verification")
	}
	wrong := grant
	wrong.OrderID = strings.Repeat("f", 64)
	core.replies["admit"] = &pb.GitStoreJsonResponse{ResultJson: bridgeJSON(t, wrong)}
	if _, err := bridge.AdmitEpay(ctx, order.ID, payload, signature); !errors.Is(err, gitstore.ErrConflict) {
		t.Fatalf("callback accepted another order's verified receipt: %v", err)
	}
}

func TestMalformedCoreResponsesAndErrorsStayBoundedAndPrivate(t *testing.T) {
	ctx := context.Background()
	secret := "synthetic-upstream-secret"
	for _, response := range []*pb.GitStoreJsonResponse{
		nil,
		{},
		{ResultJson: []byte(`{"revision":1} {"secret_key":"` + secret + `"}`)},
		{ResultJson: []byte(strings.Repeat("x", (64<<10)+1))},
		{ResultJson: []byte(`{"revision":`)},
	} {
		core := &bridgeCoreStub{replies: map[string]*pb.GitStoreJsonResponse{"merchant": response}}
		result, err := New(core).Merchant(ctx, "current-seller")
		if !errors.Is(err, gitstore.ErrPaymentUnavailable) || strings.Contains(err.Error(), secret) || bytes.Contains(bridgeJSON(t, result), []byte(secret)) {
			t.Fatal("malformed Core output escaped the bounded public projection")
		}
	}
	for _, test := range []struct {
		code codes.Code
		want error
	}{{codes.Unauthenticated, gitstore.ErrUnauthorized}, {codes.PermissionDenied, gitstore.ErrForbidden}, {codes.InvalidArgument, gitstore.ErrInvalid}, {codes.AlreadyExists, gitstore.ErrConflict}, {codes.Unavailable, gitstore.ErrPaymentUnavailable}} {
		core := &bridgeCoreStub{faults: map[string]error{"merchant": status.Error(test.code, secret)}}
		_, err := New(core).Merchant(ctx, "current-seller")
		if !errors.Is(err, test.want) || strings.Contains(err.Error(), secret) {
			t.Fatalf("Core status %s leaked detail or changed category", test.code)
		}
	}
}
