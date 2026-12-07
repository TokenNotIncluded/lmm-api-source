package app

import (
	"errors"
	"io"
	"os"
	"path/filepath"
	"testing"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/extore"
)

func TestArchivedExtoreConfigurationIsRejectedBeforeActivation(t *testing.T) {
	const base = "version=1\n[host]\ntoken_file='/tmp/host-token'\nmodules=['store']\nweb_compat=true\n" +
		"[store]\ndatabase_name='lmm_store_test'\ndatabase_url_file='/tmp/store.url'\n"
	write := func(raw string) string {
		t.Helper()
		path := filepath.Join(t.TempDir(), "extensions.toml")
		if err := os.WriteFile(path, []byte(raw), 0600); err != nil {
			t.Fatal(err)
		}
		return path
	}
	if _, err := LoadConfig(write(base)); err != nil {
		t.Fatal("ordinary Store configuration must remain valid", err)
	}
	for _, retired := range []string{
		"extore_key_file='/does-not-exist/extore-key'\n",
		"extore_redirect_uri='https://shop.example/store/manage'\n",
		"extore_key_file=''\n",
		"[store.extore_plugin]\n",
		"[store.extore_plugin]\nhost_library='/does-not-exist/host.so'\n",
	} {
		if _, err := LoadConfig(write(base + retired)); !errors.Is(err, extore.ErrArchived) {
			t.Fatalf("retired configuration must fail explicitly: %q: %v", retired, err)
		}
	}
	if err := checkExtorePlugin([]string{"--config", "/does-not-exist/config.toml"}, io.Discard); !errors.Is(err, extore.ErrArchived) {
		t.Fatalf("retired CLI mode must reject without opening its configuration: %v", err)
	}
}
