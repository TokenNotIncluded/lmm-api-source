// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package composition

import (
	"os"
	"path/filepath"
	"testing"
)

func TestGitStoreSecretsRemainOutsideRepositoryAcrossParentAliases(t *testing.T) {
	base := t.TempDir()
	repository := filepath.Join(base, "store.git")
	if err := os.Mkdir(repository, 0700); err != nil {
		t.Fatal(err)
	}
	inside := filepath.Join(repository, "key")
	outside := filepath.Join(base, "key")
	for _, path := range []string{inside, outside} {
		if err := os.WriteFile(path, []byte("synthetic-key"), 0600); err != nil {
			t.Fatal(err)
		}
	}
	alias := filepath.Join(base, "alias")
	if err := os.Symlink(repository, alias); err != nil {
		t.Fatal(err)
	}
	for _, path := range []string{inside, filepath.Join(alias, "key")} {
		if err := gitStoreSecretOutside(repository, path); err == nil {
			t.Fatal("secret in the repository became an accepted custody credential")
		}
	}
	if err := gitStoreSecretOutside(repository, outside); err != nil {
		t.Fatal(err)
	}
	for _, cfg := range []GitStoreConfig{
		{RepositoryPath: repository, IdentityFile: inside},
		{RepositoryPath: repository, IdentityFile: outside, CoreTokenFile: inside},
		{RepositoryPath: repository, IdentityFile: outside, MaxFileBytes: 65 << 20},
	} {
		if err := cfg.Validate(); err == nil {
			t.Fatal("unsafe configuration accepted")
		}
	}
	if err := (GitStoreConfig{RepositoryPath: repository, IdentityFile: outside}).Validate(); err != nil {
		t.Fatal(err)
	}
}
