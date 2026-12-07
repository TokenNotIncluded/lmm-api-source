// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package coreclient

import (
	"context"

	pb "github.com/TokenNotIncluded/lmm-api/extensions/internal/corepb"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
)

func (c *Client) QuoteGitStore(ctx context.Context, user string, in *pb.GitStoreCommandRequest) (*pb.GitStoreJsonResponse, error) {
	if !validUserCredential(user) {
		return nil, status.Error(codes.Unauthenticated, "invalid user credential")
	}
	return pb.NewCoreGitStoreClient(c.connection).QuoteGitStore(c.context(ctx, user), in)
}

func (c *Client) AuthorizeGitStore(ctx context.Context, user string, in *pb.GitStoreCommandRequest) (*pb.GitStoreJsonResponse, error) {
	if !validUserCredential(user) {
		return nil, status.Error(codes.Unauthenticated, "invalid user credential")
	}
	return pb.NewCoreGitStoreClient(c.connection).AuthorizeGitStore(c.context(ctx, user), in)
}

func (c *Client) CompleteGitStore(ctx context.Context, in *pb.GitStoreCompleteRequest) (*pb.GitStoreJsonResponse, error) {
	return pb.NewCoreGitStoreClient(c.connection).CompleteGitStore(c.context(ctx, ""), in)
}

func (c *Client) QueryGitStore(ctx context.Context, in *pb.GitStoreCommandRequest) (*pb.GitStoreJsonResponse, error) {
	return pb.NewCoreGitStoreClient(c.connection).QueryGitStore(c.context(ctx, ""), in)
}

func (c *Client) GetGitStoreMerchant(ctx context.Context, user string, in *pb.GitStoreMerchantReadRequest) (*pb.GitStoreJsonResponse, error) {
	if !validUserCredential(user) {
		return nil, status.Error(codes.Unauthenticated, "invalid user credential")
	}
	return pb.NewCoreGitStoreClient(c.connection).GetGitStoreMerchant(c.context(ctx, user), in)
}

func (c *Client) ConfigureGitStoreMerchant(ctx context.Context, user string, in *pb.GitStoreMerchantRequest) (*pb.GitStoreJsonResponse, error) {
	if !validUserCredential(user) {
		return nil, status.Error(codes.Unauthenticated, "invalid user credential")
	}
	return pb.NewCoreGitStoreClient(c.connection).ConfigureGitStoreMerchant(c.context(ctx, user), in)
}

func (c *Client) GetGitStorePaymentMethods(ctx context.Context, user string, in *pb.GitStorePaymentMethodsRequest) (*pb.GitStoreJsonResponse, error) {
	if !validUserCredential(user) {
		return nil, status.Error(codes.Unauthenticated, "invalid user credential")
	}
	return pb.NewCoreGitStoreClient(c.connection).GetGitStorePaymentMethods(c.context(ctx, user), in)
}

func (c *Client) AdmitGitStoreEpay(ctx context.Context, in *pb.GitStoreEpayRequest) (*pb.GitStoreJsonResponse, error) {
	return pb.NewCoreGitStoreClient(c.connection).AdmitGitStoreEpay(c.context(ctx, ""), in)
}
