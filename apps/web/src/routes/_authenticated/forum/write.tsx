/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { createFileRoute } from '@tanstack/react-router'

import { GitForumWriter } from '@/features/gitforum'
import { parseForumSearch } from '@/features/gitforum/model'

export const Route = createFileRoute('/_authenticated/forum/write')({
  validateSearch: parseForumSearch,
  component: function ForumWriteRoute() {
    return <GitForumWriter search={Route.useSearch()} />
  },
})
