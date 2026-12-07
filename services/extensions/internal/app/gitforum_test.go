// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package app

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestGitForumTypedConfigurationIsExplicitAndStrict(t *testing.T) {
	const host = "version=1\n[host]\ntoken_file='/tmp/forum-host-token'\nmodules=['gitforum']\npublic_origin='https://account.example'\nweb_compat=true\n"
	const forum = "[gitforum]\nowner='example'\nrepository='forum'\nbranch='main'\nsite_url='https://example.github.io/forum/'\ntoken_file='/tmp/forum-github-token'\nauthor_key_file='/tmp/forum-author-key'\n"
	load := func(raw string) (GoConfig, error) {
		t.Helper()
		path := filepath.Join(t.TempDir(), "extensions.toml")
		if err := os.WriteFile(path, []byte(raw), 0600); err != nil {
			t.Fatal(err)
		}
		return LoadConfig(path)
	}
	cfg, err := load(host + forum)
	if err != nil || cfg.GitForum.Owner != "example" || cfg.GitForum.Repository != "forum" || cfg.GitForum.Branch != "main" || cfg.GitForum.SiteURL != "https://example.github.io/forum/" || cfg.GitForum.TokenFile != "/tmp/forum-github-token" || cfg.GitForum.AuthorKeyFile != "/tmp/forum-author-key" {
		t.Fatalf("complete GitForum config lost: %#v %v", cfg.GitForum, err)
	}
	without, err := load(strings.Replace(host, "modules=['gitforum']", "modules=['none']", 1))
	if err != nil || without.GitForum.Configured() {
		t.Fatalf("GitForum was implicitly configured: %v", err)
	}
	for _, tc := range []struct{ name, raw string }{
		{"missing-owner", strings.Replace(forum, "owner='example'\n", "", 1)},
		{"missing-token", strings.Replace(forum, "token_file='/tmp/forum-github-token'\n", "", 1)},
		{"relative-key", strings.Replace(forum, "'/tmp/forum-author-key'", "'relative-key'", 1)},
		{"shared-path", strings.Replace(forum, "'/tmp/forum-author-key'", "'/tmp/forum-github-token'", 1)},
		{"case-alias", strings.Replace(forum, "owner=", "Owner=", 1)},
		{"unknown-field", forum + "implicit_fallback=true\n"},
		{"inline-token", forum + "token='secret-must-not-appear'\n"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			_, err := load(host + tc.raw)
			if err == nil {
				t.Fatal("invalid GitForum config was accepted")
			}
			if strings.Contains(err.Error(), "secret-must-not-appear") {
				t.Fatal("configuration error leaked inline secret")
			}
		})
	}
}
