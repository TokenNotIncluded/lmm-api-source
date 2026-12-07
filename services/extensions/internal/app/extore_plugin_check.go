package app

import (
	"io"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/extore"
)

// Keep the old CLI spelling as an explicit retirement error. Do not read a
// configuration, credential, database or shared library for this retired mode.
func checkExtorePlugin(_ []string, _ io.Writer) error {
	return extore.ErrArchived
}
