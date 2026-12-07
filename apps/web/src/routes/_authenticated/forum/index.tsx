/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { createFileRoute } from '@tanstack/react-router'

import { ForumBrowser } from '@/features/gitforum/browse'
import { parseForumBrowseSearch } from '@/features/gitforum/read'

export const Route = createFileRoute('/_authenticated/forum/')({
  validateSearch: parseForumBrowseSearch,
  component: ForumPage,
})

function ForumPage() {
  return <ForumBrowser search={Route.useSearch()} />
}
