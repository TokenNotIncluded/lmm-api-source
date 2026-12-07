package extore

import (
	"context"
	"errors"
	"testing"
)

func TestArchivedNativeReaderNeverLoadsLibraries(t *testing.T) {
	for _, cfg := range []NativeConfig{{}, {HostLibrary: "/does-not-exist/host.so", PluginLibrary: "/does-not-exist/plugin.so"}} {
		if reader, err := NewNativeCatalogReader(cfg); reader != nil || !errors.Is(err, ErrArchived) {
			t.Fatalf("retired native constructor must reject: reader=%v error=%v", reader, err)
		}
	}
	var reader *NativeCatalogReader
	if data, err := reader.ReadCatalog(context.Background(), "https://example.test", "synthetic"); data != nil || !errors.Is(err, ErrArchived) {
		t.Fatalf("retired catalog transport must reject: data=%v error=%v", data, err)
	}
	if err := reader.Close(); err != nil {
		t.Fatal(err)
	}
}
