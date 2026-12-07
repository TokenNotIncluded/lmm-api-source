// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package app

func gitForumConfigurationKey(key string) bool {
	switch key {
	case "gitforum", "gitforum.owner", "gitforum.repository", "gitforum.branch",
		"gitforum.site_url", "gitforum.token_file", "gitforum.author_key_file":
		return true
	}
	return false
}
