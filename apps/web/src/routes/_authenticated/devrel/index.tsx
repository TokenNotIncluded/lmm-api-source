/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { createFileRoute } from '@tanstack/react-router'

import { DevRelDirectory, parseDevRelSearch } from '@/features/devrel'

export const Route = createFileRoute('/_authenticated/devrel/')({
  validateSearch: parseDevRelSearch,
  component: DevRelPage,
})

function DevRelPage() {
  return <DevRelDirectory search={Route.useSearch()} />
}

