// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package composition

import (
	"errors"
	"path/filepath"
	"slices"

	"github.com/LIghtJUNction/gitforum"
	"github.com/TokenNotIncluded/lmm-api/extensions/internal/coreclient"
)

// GitForumConfig stores configuration only. Markdown and reactions live in Git.
type GitForumConfig struct {
	Owner         string `toml:"owner"`
	Repository    string `toml:"repository"`
	Branch        string `toml:"branch"`
	SiteURL       string `toml:"site_url"`
	TokenFile     string `toml:"token_file"`
	AuthorKeyFile string `toml:"author_key_file"`
}

func (c GitForumConfig) Configured() bool { return c != (GitForumConfig{}) }

func (c GitForumConfig) Validate() error {
	if !c.Configured() {
		return nil
	}
	if c.Owner == "" || c.Repository == "" || c.Branch == "" || c.SiteURL == "" ||
		!filepath.IsAbs(c.TokenFile) || filepath.Clean(c.TokenFile) != c.TokenFile ||
		!filepath.IsAbs(c.AuthorKeyFile) || filepath.Clean(c.AuthorKeyFile) != c.AuthorKeyFile ||
		c.TokenFile == c.AuthorKeyFile {
		return errors.New("gitforum requires owner, repository, branch, site_url and two independent absolute credential paths")
	}
	return nil
}

func validateGitForumSelection(cfg Config) error {
	if err := cfg.GitForum.Validate(); err != nil {
		return err
	}
	if slices.Contains(cfg.Selected, "gitforum") != cfg.GitForum.Configured() {
		return errors.New("gitforum requires explicit module selection and complete GitHub configuration")
	}
	if cfg.GitForum.Configured() && cfg.HostPublicOrigin == "" {
		return errors.New("gitforum requires host.public_origin for authenticated submissions")
	}
	return nil
}

func (r *Runtime) composeGitForum(cfg Config, credentials ...[]byte) error {
	if !cfg.GitForum.Configured() {
		return nil
	}
	token, err := coreclient.ReadTokenFile(cfg.GitForum.TokenFile)
	if err != nil {
		return err
	}
	key, err := coreclient.ReadPrivateFile(cfg.GitForum.AuthorKeyFile, 32)
	if err != nil || len(key) != 32 {
		return errors.New("gitforum author key must contain exactly 32 private bytes")
	}
	if err := independentRuntimeCredentials(append(credentials, token, key)...); err != nil {
		return err
	}
	r.GitForum, err = gitforum.New(gitforum.Config{
		Owner: cfg.GitForum.Owner, Repository: cfg.GitForum.Repository, Branch: cfg.GitForum.Branch,
		SiteURL: cfg.GitForum.SiteURL, Token: string(token), AuthorKey: key,
	})
	return err
}
