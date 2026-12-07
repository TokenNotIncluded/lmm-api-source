// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package app

func devRelConfigurationKey(key string) bool {
	switch key {
	case "devrel", "devrel.site_url", "devrel.repository":
		return true
	}
	return false
}
