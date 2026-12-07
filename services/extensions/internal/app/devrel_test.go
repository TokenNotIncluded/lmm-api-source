// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package app

import (
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestDevRelPublicWebStartsWithoutCoreCredentials(t *testing.T) {
	for _, entry := range os.Environ() {
		key, _, _ := strings.Cut(entry, "=")
		if strings.HasPrefix(key, "LMM_") || key == "SQL_DSN" || key == "LOG_SQL_DSN" || key == "DATABASE_URL" {
			t.Setenv(key, "")
		}
	}
	occupied, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer occupied.Close()
	root := t.TempDir()
	token := filepath.Join(root, "host-token")
	if err := os.WriteFile(token, []byte(strings.Repeat("h", 40)), 0600); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(root, "extensions.toml")
	raw := fmt.Sprintf("version=1\n[host]\nlisten=%q\nlocal_http=true\npublic_origin=%q\ntoken_file=%q\nmodules=['devrel']\nweb_compat=true\n[devrel]\nsite_url='https://example.github.io/devrel/'\nrepository='https://github.com/example/devrel'\n", occupied.Addr().String(), "http://"+occupied.Addr().String(), token)
	if err := os.WriteFile(path, []byte(raw), 0600); err != nil {
		t.Fatal(err)
	}
	previous := os.Args
	os.Args = []string{"lmm-extensions", "--config", path}
	defer func() { os.Args = previous }()
	if err := Run(); err == nil || !strings.Contains(err.Error(), "bind extension listener:") {
		t.Fatalf("public reader required unrelated Core/storage setup: %v", err)
	}
}

func TestDevRelTypedConfigurationUsesOnlyPublicSources(t *testing.T) {
	const host = "version=1\n[host]\ntoken_file='/tmp/devrel-host-token'\nmodules=['devrel']\npublic_origin='https://account.example'\nweb_compat=true\n"
	const dataset = "[devrel]\nsite_url='https://example.github.io/devrel/'\nrepository='https://github.com/example/devrel'\n"
	load := func(raw string) (GoConfig, error) {
		t.Helper()
		path := filepath.Join(t.TempDir(), "extensions.toml")
		if err := os.WriteFile(path, []byte(raw), 0600); err != nil {
			t.Fatal(err)
		}
		return LoadConfig(path)
	}
	cfg, err := load(host + dataset)
	if err != nil || cfg.DevRel.SiteURL != "https://example.github.io/devrel/" || cfg.DevRel.Repository != "https://github.com/example/devrel" {
		t.Fatalf("public dataset configuration lost: %#v %v", cfg.DevRel, err)
	}
	off, err := load(strings.Replace(host, "modules=['devrel']", "modules=['none']", 1))
	if err != nil || off.DevRel.Configured() {
		t.Fatalf("unselected dataset implicitly configured: %v", err)
	}
	for _, tc := range []struct{ name, raw string }{
		{"missing-repository", strings.Replace(dataset, "repository='https://github.com/example/devrel'\n", "", 1)},
		{"http", strings.Replace(dataset, "https://example.github.io", "http://example.github.io", 1)},
		{"foreign-host", strings.Replace(dataset, "example.github.io", "example.test", 1)},
		{"unknown-key", dataset + "implicit_fallback=true\n"},
		{"case-alias", strings.Replace(dataset, "site_url=", "SiteURL=", 1)},
		{"inline-token", dataset + "token='secret-must-not-appear'\n"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			_, err := load(host + tc.raw)
			if err == nil {
				t.Fatal("invalid public dataset configuration accepted")
			}
			if strings.Contains(err.Error(), "secret-must-not-appear") {
				t.Fatal("configuration error exposed an unrelated secret")
			}
		})
	}
}
