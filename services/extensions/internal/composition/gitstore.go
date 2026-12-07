// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package composition

import (
	"context"
	"errors"
	"path/filepath"
	"slices"
	"strings"

	"github.com/LIghtJUNction/gitstore"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/coreclient"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/gitstorefunds"
)

// GitStoreConfig names an already initialized private Git repository. Startup
// never creates repositories, schema, fulfillment keys or payment credentials.
type GitStoreConfig struct {
	RepositoryPath string `toml:"repository_path"`
	IdentityFile   string `toml:"identity_file"`
	CoreTokenFile  string `toml:"core_token_file"`
	MaxFileBytes   int64  `toml:"max_file_bytes"`
}

func (c GitStoreConfig) Configured() bool { return c != (GitStoreConfig{}) }

func (c GitStoreConfig) Validate() error {
	if !c.Configured() {
		return nil
	}
	absolute := func(path string) bool {
		return path != "" && filepath.IsAbs(path) && filepath.Clean(path) == path && !strings.ContainsAny(path, "\x00\r\n")
	}
	if !absolute(c.RepositoryPath) || !absolute(c.IdentityFile) ||
		c.CoreTokenFile != "" && !absolute(c.CoreTokenFile) ||
		c.RepositoryPath == c.IdentityFile || c.IdentityFile == c.CoreTokenFile ||
		c.RepositoryPath == c.CoreTokenFile || c.MaxFileBytes < 0 || c.MaxFileBytes > gitstore.MaxFileBytesLimit {
		return errors.New("gitstore requires a private repository, an independent absolute identity path and a bounded file size")
	}
	for _, path := range []string{c.IdentityFile, c.CoreTokenFile} {
		if path != "" && gitStorePathContains(c.RepositoryPath, path) {
			return errors.New("gitstore private credentials must be outside the data repository")
		}
	}
	return nil
}

func gitStorePathContains(repository, path string) bool {
	relative, err := filepath.Rel(repository, path)
	return err != nil || relative == "." ||
		relative != ".." && !strings.HasPrefix(relative, ".."+string(filepath.Separator))
}

// Lexical validation alone misses symlinked parents. Check canonical existing
// paths before reading a secret or opening the repository.
func gitStoreSecretOutside(repository, secret string) error {
	canonicalRepo, err := filepath.EvalSymlinks(repository)
	if err != nil {
		return errors.New("gitstore private repository is unavailable")
	}
	canonicalSecret, err := filepath.EvalSymlinks(secret)
	if err != nil || gitStorePathContains(canonicalRepo, canonicalSecret) {
		return errors.New("gitstore private credential is unavailable or inside the data repository")
	}
	return nil
}

func validateGitStoreSelection(cfg Config) error {
	if err := cfg.GitStore.Validate(); err != nil {
		return err
	}
	if slices.Contains(cfg.Selected, "gitstore") != cfg.GitStore.Configured() {
		return errors.New("gitstore requires explicit module selection and complete repository configuration")
	}
	if cfg.GitStore.Configured() && cfg.HostPublicOrigin == "" {
		return errors.New("gitstore requires host.public_origin for authenticated operations")
	}
	return nil
}

func (r *Runtime) composeGitStore(ctx context.Context, cfg Config, credentials ...[]byte) error {
	if !cfg.GitStore.Configured() {
		return nil
	}
	for _, path := range []string{cfg.GitStore.IdentityFile, cfg.GitStore.CoreTokenFile} {
		if path != "" {
			if err := gitStoreSecretOutside(cfg.GitStore.RepositoryPath, path); err != nil {
				return err
			}
		}
	}
	identity, err := coreclient.ReadPrivateFile(cfg.GitStore.IdentityFile, 4096)
	if err != nil {
		return err
	}
	var token []byte
	if cfg.GitStore.CoreTokenFile != "" {
		token, err = coreclient.ReadTokenFile(cfg.GitStore.CoreTokenFile)
		if err != nil {
			return err
		}
	}
	otherCredentials := append(slices.Clone(credentials), identity, token)
	// Include separately loaded peer credentials so equal contents at different
	// paths cannot silently combine payment, identity or delivery authority.
	for _, path := range []string{
		cfg.CheckinTokenFile, cfg.DirectoryAdTokenFile, cfg.HeroSMSTokenFile,
		cfg.MarketReviewTokenFile, cfg.ToolMarketTokenFile, cfg.ToolMarketWitnessTokenFile,
		cfg.UserReadTokenFile, cfg.StoreStockKeyFile, cfg.GitForum.TokenFile, cfg.GitForum.AuthorKeyFile,
	} {
		if path == "" {
			continue
		}
		other, readErr := coreclient.ReadPrivateFile(path, 4096)
		if readErr != nil {
			return readErr
		}
		if err := independentRuntimeCredentials(identity, token, other); err != nil {
			return err
		}
	}
	if err := independentRuntimeCredentials(otherCredentials...); err != nil {
		return err
	}
	var payments gitstore.PaymentAuthorizer
	if len(token) != 0 {
		client, err := coreclient.New(cfg.Socket, token)
		if err != nil {
			return err
		}
		r.close = append(r.close, client.Close)
		r.GitStoreFunds = gitstorefunds.New(client)
		payments = r.GitStoreFunds
	}
	r.GitStore, err = gitstore.Open(ctx, gitstore.Config{
		Path: cfg.GitStore.RepositoryPath, Identity: strings.TrimSpace(string(identity)),
		MaxFileBytes: cfg.GitStore.MaxFileBytes,
	}, gitstore.Options{Payments: payments})
	return err
}
