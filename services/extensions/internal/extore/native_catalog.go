package extore

import (
	"context"
	"errors"
)

const maxCatalogBytes = 16 << 20

// ErrArchived is returned before loading native code or reading old credentials.
var ErrArchived = errors.New("Extore is archived; remove store.extore_key_file, store.extore_redirect_uri and store.extore_plugin from the active configuration; retain historical data and key files")

// CatalogReader is retained for historical HTTP-client and Store contract tests.
// The application no longer assembles an Extore catalog transport.
type CatalogReader interface {
	ReadCatalog(context.Context, string, string) ([]byte, error)
}

// NativeConfig decodes retired configuration so callers can report its migration.
// No value can enable loading a shared library.
type NativeConfig struct {
	HostLibrary   string `toml:"host_library"`
	PluginLibrary string `toml:"plugin_library"`
	CAFile        string `toml:"ca_file"`
	HostSHA256    string `toml:"host_sha256"`
	PluginSHA256  string `toml:"plugin_sha256"`
}

func (c NativeConfig) Enabled() bool {
	return c.HostLibrary != "" || c.PluginLibrary != "" || c.CAFile != "" || c.HostSHA256 != "" || c.PluginSHA256 != ""
}

func (c NativeConfig) Validate() error {
	if c.Enabled() {
		return ErrArchived
	}
	return nil
}

// NativeCatalogReader is a source-compatible retirement stub; it owns no worker,
// file descriptor, native handle or network transport.
type NativeCatalogReader struct{}

func NewNativeCatalogReader(NativeConfig) (*NativeCatalogReader, error) {
	return nil, ErrArchived
}

func (*NativeCatalogReader) ReadCatalog(context.Context, string, string) ([]byte, error) {
	return nil, ErrArchived
}

func (*NativeCatalogReader) Close() error { return nil }
