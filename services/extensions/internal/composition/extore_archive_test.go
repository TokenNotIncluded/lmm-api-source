package composition

import (
	"context"
	"errors"
	"testing"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/extore"
)

func TestArchivedExtoreCannotBeAssembled(t *testing.T) {
	for _, cfg := range []Config{
		{StoreExtoreKeyFile: "/does-not-exist/key"},
		{StoreExtoreRedirectURI: "https://shop.example/store/manage"},
		{StoreExtorePlugin: extore.NativeConfig{HostLibrary: "/does-not-exist/host.so"}},
	} {
		if runtime, err := New(context.Background(), cfg); runtime != nil || !errors.Is(err, extore.ErrArchived) {
			t.Fatalf("retired assembly must reject before opening any dependencies: runtime=%v error=%v", runtime, err)
		}
	}
}
