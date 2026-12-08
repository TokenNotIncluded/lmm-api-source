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
import { ArrowRight, Blocks } from 'lucide-react'
import { useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'

import { StoreIcon } from '@/components/layout/components/store-icon'
import { Button } from '@/components/ui/button'
import { HomeLanding } from '@/features/home/home-landing'
import { useStatus } from '@/hooks/use-status'
import { useSystemConfig } from '@/hooks/use-system-config'
import { useTopNavLinks } from '@/hooks/use-top-nav-links'
import { getAuthenticatedLandingRoute } from '@/lib/console-activation'
import { parseHeaderNavModulesFromStatus } from '@/lib/nav-modules'
import { useAuthStore } from '@/stores/auth-store'

import { ForgePublicShell } from './forge-public-shell'

export function ForgeHome() {
  const { t, i18n } = useTranslation()
  const user = useAuthStore((state) => state.auth.user)
  const { status } = useStatus()
  const { systemName } = useSystemConfig()
  const navLinks = useTopNavLinks('public')
  const navigation = parseHeaderNavModulesFromStatus(status)
  const pricingLink = navLinks.find((link) => link.href === '/pricing')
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
  }, [presetLanguage])

  return (
    <ForgePublicShell>
      <HomeLanding
        rootRef={rootRef}
        brandName={systemName}
        navigation={navigation}
        t={t}
        toolMarketAction={
          <Button
            size='lg'
            className='lmm-tools-action'
            render={<Link to='/ssmcp' />}
          >
            <Blocks data-icon='inline-start' aria-hidden='true' />
            {t('Open ssmcpd')}
            <ArrowRight data-icon='inline-end' aria-hidden='true' />
          </Button>
        }
        primaryAction={
          <Button
            size='lg'
            variant='outline'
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
            <ArrowRight data-icon='inline-end' />
          </Button>
        }
        storeAction={
          <Button size='lg' render={<Link to='/store' />}>
            <StoreIcon data-icon='inline-start' aria-hidden='true' />
            {t('Browse products')}
          </Button>
        }
        pricingAction={
          pricingLink ? (
            <Link
              to={pricingLink.requiresAuth ? '/sign-in' : '/pricing'}
              search={
                pricingLink.requiresAuth ? { redirect: '/pricing' } : undefined
              }
              className='lmm-text-link'
            >
              {t('View pricing')}
              <ArrowRight aria-hidden='true' />
            </Link>
          ) : null
        }
      />
    </ForgePublicShell>
  )
}
