/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { createFileRoute, redirect } from '@tanstack/react-router'

import { PluginsPage } from '@/features/plugins'
import {
  canOpenConfiguration,
  configurationOwner,
} from '@/features/plugins/configuration'
import { hasPermission } from '@/lib/admin-permissions'
import { ROLE } from '@/lib/roles'
import { useAuthStore } from '@/stores/auth-store'

export const Route = createFileRoute('/_authenticated/extensions/plugins/')({
  validateSearch: (search): { configure?: string } => ({
    configure:
      typeof search.configure === 'string' &&
      (search.configure === 'payments' || configurationOwner(search.configure))
        ? search.configure
        : undefined,
  }),
  beforeLoad: ({ location, search }) => {
    const { auth } = useAuthStore.getState()
    const legacyPayments = search.configure === 'payments'
    if (
      !auth.session ||
      !auth.accessToken ||
      !auth.user ||
      auth.user.role < ROLE.ADMIN ||
      (search.configure === 'acquisition' &&
        !hasPermission(auth.user, 'acquisition', 'read')) ||
      (search.configure &&
        !(legacyPayments
          ? auth.user.role === ROLE.SUPER_ADMIN
          : canOpenConfiguration(
              search.configure,
              auth.user.role === ROLE.SUPER_ADMIN
            )))
    ) {
      throw redirect({ to: '/403' })
    }
    if (legacyPayments) {
      throw redirect({
        to: '/system-settings/billing/$section',
        params: { section: 'payment' },
        hash: location.hash,
        replace: true,
      })
    }
  },
  component: function PluginSettingsRoute() {
    const { configure } = Route.useSearch()
    const navigate = Route.useNavigate()
    return (
      <PluginsPage
        panel={configure}
        onPanelChange={(panel) => {
          void navigate({
            search: (previous) => ({ ...previous, configure: panel }),
            resetScroll: false,
          })
        }}
      />
    )
  },
})
