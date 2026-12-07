// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package app

func gitStoreConfigurationKey(key string) bool {
	switch key {
	case "gitstore", "gitstore.repository_path", "gitstore.identity_file",
		"gitstore.core_token_file", "gitstore.max_file_bytes":
		return true
	}
	return false
}
