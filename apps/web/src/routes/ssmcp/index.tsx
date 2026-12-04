/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { createFileRoute } from '@tanstack/react-router'

import { PluginRouteShell } from '@/features/plugins/route-shell'
import { SsmcpPage } from '@/features/ssmcp'

export const Route = createFileRoute('/ssmcp/')({
  staticData: { pluginShell: true },
  component: () => (
    <PluginRouteShell>
      <SsmcpPage />
    </PluginRouteShell>
  ),
})
