/*
Copyright (C) 2026 LIghtJUNction
SPDX-License-Identifier: AGPL-3.0-or-later
*/
import { createFileRoute, redirect } from '@tanstack/react-router'

export const Route = createFileRoute('/tool-market/')({
  beforeLoad: () => {
    throw redirect({ to: '/ssmcp', replace: true })
  },
})
