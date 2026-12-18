/*
Copyright (C) 2023-2026 QuantumNous

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program. If not, see <https://www.gnu.org/licenses/>.

For commercial licensing, please contact support@quantumnous.com
*/
import { Link } from '@tanstack/react-router'
import { ArrowRight } from 'lucide-react'
import { useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { HomeLanding } from '@/features/home/home-landing'
import { useSystemConfig } from '@/hooks/use-system-config'
import { getAuthenticatedLandingRoute } from '@/lib/console-activation'
import { DEFAULT_LOGO, DEFAULT_SYSTEM_NAME } from '@/lib/constants'
import { useAuthStore } from '@/stores/auth-store'

import { ForgePublicShell } from './forge-public-shell'

export function ForgeHome() {
  const { t, i18n } = useTranslation()
  const user = useAuthStore((state) => state.auth.user)
  const { systemName, logo } = useSystemConfig()
  const rootRef = useRef<HTMLElement>(null)
  const presetLanguage = i18n.resolvedLanguage || i18n.language || 'en'
  useEffect(() => {
    const root = rootRef.current
    if (!root) return
    let disposed = false
    let release = () => {}
    root.dataset.motion = 'loading'
    void import('@/features/home/home-motion')
      .then(({ mountHomeMotion }) => {
        if (!disposed) release = mountHomeMotion(root)
      })
      .catch(() => {
        if (!disposed) root.dataset.motion = 'static'
      })
    return () => {
      disposed = true
      release()
    }
  }, [presetLanguage, systemName])

  return (
    <ForgePublicShell>
      <HomeLanding
        rootRef={rootRef}
        brandName={systemName}
        showBrandMark={
          logo === DEFAULT_LOGO && systemName === DEFAULT_SYSTEM_NAME
        }
        t={t}
        primaryAction={
          <Button
            size='lg'
            className='lmm-account-action'
            render={
              <Link
                data-account-action
                to={getAuthenticatedLandingRoute(user)}
                search={!user ? { redirect: '/dashboard' } : undefined}
              />
            }
          >
            {user ? t('Open console') : t('Sign in')}
            <ArrowRight data-icon='inline-end' aria-hidden='true' />
          </Button>
        }
      />
    </ForgePublicShell>
  )
}
