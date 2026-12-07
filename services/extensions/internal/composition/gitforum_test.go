// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package composition

import (
	"bytes"
	"context"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

func gitForumPrivate(t *testing.T, name string, data []byte) string {
	t.Helper()
	path := filepath.Join(t.TempDir(), name)
	if err := os.WriteFile(path, data, 0600); err != nil {
		t.Fatal(err)
	}
	return path
}

func gitForumConfig(t *testing.T) Config {
	t.Helper()
	return Config{
		Selected: []string{"gitforum"}, Socket: "/tmp/gitforum-unused-core.sock",
		TokenFile:      gitForumPrivate(t, "identity", bytes.Repeat([]byte("i"), 40)),
		HostCredential: bytes.Repeat([]byte("h"), 40), HostPublicOrigin: "https://account.example",
		GitForum: GitForumConfig{Owner: "example", Repository: "forum", Branch: "main", SiteURL: "https://example.github.io/forum/",
			TokenFile:     gitForumPrivate(t, "github", bytes.Repeat([]byte("g"), 40)),
			AuthorKeyFile: gitForumPrivate(t, "author", bytes.Repeat([]byte("a"), 32))},
	}
}

func TestGitForumRequiresExplicitSelectionAndCompleteConfiguration(t *testing.T) {
	base := gitForumConfig(t)
	for _, tc := range []struct {
		name   string
		change func(*Config)
	}{
		{"unselected", func(c *Config) { c.Selected = nil }},
		{"unconfigured", func(c *Config) { c.GitForum = GitForumConfig{} }},
		{"owner", func(c *Config) { c.GitForum.Owner = "" }},
		{"repository", func(c *Config) { c.GitForum.Repository = "" }},
		{"branch", func(c *Config) { c.GitForum.Branch = "" }},
		{"site", func(c *Config) { c.GitForum.SiteURL = "" }},
		{"token", func(c *Config) { c.GitForum.TokenFile = "" }},
		{"key", func(c *Config) { c.GitForum.AuthorKeyFile = "" }},
		{"relative-token", func(c *Config) { c.GitForum.TokenFile = "relative-token" }},
		{"unclean-key", func(c *Config) { c.GitForum.AuthorKeyFile = "/tmp/../author" }},
		{"shared-path", func(c *Config) { c.GitForum.AuthorKeyFile = c.GitForum.TokenFile }},
		{"origin", func(c *Config) { c.HostPublicOrigin = "" }},
	} {
		t.Run(tc.name, func(t *testing.T) {
			cfg := base
			tc.change(&cfg)
			runtime, err := New(context.Background(), cfg)
			if runtime != nil {
				_ = runtime.Close()
				t.Fatal("invalid configuration assembled a runtime")
			}
			if err == nil || !strings.Contains(err.Error(), "gitforum") {
				t.Fatalf("expected GitForum configuration rejection, got %v", err)
			}
		})
	}
	if selected, err := SelectModules("gitforum", nil); err != nil || !reflect.DeepEqual(selected, []string{"gitforum"}) {
		t.Fatalf("module missing from selection: %v %v", selected, err)
	}
	runtime, err := New(context.Background(), base)
	if err != nil {
		t.Fatal(err)
	}
	defer runtime.Close()
	if runtime.GitForum == nil || runtime.Store != nil || runtime.Community != nil || runtime.Support != nil {
		t.Fatal("GitForum requires unrelated content storage")
	}
	if runtime.GitForum.RepositoryURL() != "https://github.com/example/forum" {
		t.Fatal("repository configuration was lost")
	}
	found := false
	for _, descriptor := range runtime.ModuleDescriptors() {
		if descriptor.Name == "gitforum" {
			found = true
			if descriptor.Version != "0.1.0" || !reflect.DeepEqual(descriptor.NavigationPaths, []string{"/forum"}) || len(descriptor.Requires) != 0 {
				t.Fatalf("unexpected GitForum descriptor: %#v", descriptor)
			}
		}
	}
	if !found {
		t.Fatal("GitForum descriptor not registered")
	}
	off, err := New(context.Background(), Config{})
	if err != nil {
		t.Fatal(err)
	}
	defer off.Close()
	if off.GitForum != nil {
		t.Fatal("unconfigured GitForum was implicitly assembled")
	}
}

func TestGitForumCredentialsArePrivateIndependentAndNotExposed(t *testing.T) {
	for _, tc := range []struct {
		name   string
		change func(*testing.T, *Config)
	}{
		{"host-token-alias", func(t *testing.T, c *Config) { c.GitForum.TokenFile = gitForumPrivate(t, "github", c.HostCredential) }},
		{"identity-token-alias", func(t *testing.T, c *Config) { c.GitForum.TokenFile = c.TokenFile }},
		{"author-token-alias", func(t *testing.T, c *Config) {
			c.GitForum.TokenFile = gitForumPrivate(t, "github", bytes.Repeat([]byte("a"), 32))
		}},
		{"short-key", func(t *testing.T, c *Config) {
			c.GitForum.AuthorKeyFile = gitForumPrivate(t, "author", bytes.Repeat([]byte("a"), 31))
		}},
		{"long-key", func(t *testing.T, c *Config) {
			c.GitForum.AuthorKeyFile = gitForumPrivate(t, "author", bytes.Repeat([]byte("a"), 33))
		}},
		{"public-token", func(t *testing.T, c *Config) {
			if err := os.Chmod(c.GitForum.TokenFile, 0644); err != nil {
				t.Fatal(err)
			}
		}},
		{"symlink-key", func(t *testing.T, c *Config) {
			p := filepath.Join(t.TempDir(), "key-link")
			if err := os.Symlink(c.GitForum.AuthorKeyFile, p); err != nil {
				t.Fatal(err)
			}
			c.GitForum.AuthorKeyFile = p
		}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			cfg := gitForumConfig(t)
			tc.change(t, &cfg)
			runtime, err := New(context.Background(), cfg)
			if runtime != nil {
				_ = runtime.Close()
				t.Fatal("unsafe GitForum credentials assembled")
			}
			if err == nil {
				t.Fatal("unsafe credentials accepted")
			}
			for _, secret := range []string{cfg.GitForum.TokenFile, cfg.GitForum.AuthorKeyFile, strings.Repeat("g", 40), strings.Repeat("a", 32)} {
				if strings.Contains(err.Error(), secret) {
					t.Fatalf("configuration error disclosed a credential or path: %v", err)
				}
			}
		})
	}
}
