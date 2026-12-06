// Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later.
package app

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestSSMCPStoreTypedBindings(t *testing.T) {
	base := "version=1\n[host]\ntoken_file='/tmp/host-token'\nmodules=['store']\nweb_compat=true\n[store]\ndatabase_name='lmm_store_test'\ndatabase_url_file='/tmp/store.url'\n"
	binding := "[[store.ssmcp_skus]]\nproduct_id='product'\nshop_id='" + strings.Repeat("a", 64) + "'\nvariant_id='variant'\nseller_kind='personal'\nseller_id=1\n"
	load := func(raw string) (GoConfig, error) {
		p := filepath.Join(t.TempDir(), "extensions.toml")
		if err := os.WriteFile(p, []byte(raw), 0600); err != nil {
			t.Fatal(err)
		}
		return LoadConfig(p)
	}
	cfg, err := load(base + binding)
	if err != nil || len(cfg.Store.SSMCPSKUs) != 1 || cfg.Store.SSMCPSKUs[0].SellerID != 1 {
		t.Fatal(cfg, err)
	}
	for _, raw := range []string{
		base + binding + binding,
		base + strings.Replace(binding, "seller_id=1", "seller_id=0", 1),
		base + strings.Replace(binding, "seller_id=1", "SellerID=1", 1),
		base + strings.Replace(binding, strings.Repeat("a", 64), "invalid", 1),
		base + binding + "unknown=true\n",
		strings.Replace(base, "web_compat=true", "web_compat=false", 1) + binding,
	} {
		if _, err := load(raw); err == nil {
			t.Fatal("accepted invalid binding")
		}
	}
}
