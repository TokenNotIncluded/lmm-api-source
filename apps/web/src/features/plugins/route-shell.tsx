/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import type { ReactNode } from 'react'

import { AuthenticatedLayout } from '@/components/layout'
import { PublicLayout } from '@/components/layout/components/public-layout'
import { useAuthStore } from '@/stores/auth-store'

declare module '@tanstack/react-router' {
  interface StaticDataRouteOption {
    pluginShell?: boolean
  }
}

export function PluginRouteShell({ children }: { children: ReactNode }) {
  const signedIn = useAuthStore(
    (state) => !!state.auth.user && !!state.auth.accessToken
  )
  if (signedIn) return <AuthenticatedLayout>{children}</AuthenticatedLayout>

  return (
    <PublicLayout showMainContainer={false}>
      <div className='console-editorial bg-background @container/content flex min-h-svh flex-col'>
        {children}
      </div>
    </PublicLayout>
  )
}
