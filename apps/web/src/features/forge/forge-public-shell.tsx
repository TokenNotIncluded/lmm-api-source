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
import { useRouterState } from '@tanstack/react-router'
import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'

import { BrandLogo } from '@/components/brand-logo'
import { PublicLayout } from '@/components/layout/components/public-layout'
import { LMM_BRAND_NAME } from '@/components/lmm-brand-mark'
import { useSystemConfig } from '@/hooks/use-system-config'
import { useTopNavLinks } from '@/hooks/use-top-nav-links'
import { DEFAULT_LOGO, DEFAULT_SYSTEM_NAME } from '@/lib/constants'
import { useAuthStore } from '@/stores/auth-store'

import './forge-public-shell.css'
import './forge-navigation.css'

type ForgePublicShellProps = {
  children: React.ReactNode
  homeAction?: React.ReactNode
}

export function ForgePublicShell(props: ForgePublicShellProps) {
  const { t } = useTranslation()
  const { systemName, logo } = useSystemConfig()
  const usesDefaultBrand =
    logo === DEFAULT_LOGO && systemName === DEFAULT_SYSTEM_NAME
  const siteName = usesDefaultBrand ? LMM_BRAND_NAME : systemName
  const isHome = useRouterState({
    select: (state) => state.location.pathname === '/',
  })
  const signedIn = useAuthStore((state) => Boolean(state.auth.user))
  const links = useTopNavLinks('public')
  const navLinks =
    isHome && links.length
      ? [
          ...links.filter((link) => link.href !== '/'),
          { title: t('Store'), href: '/store', secondary: true },
        ]
      : links.map((link) =>
          link.href === '/' ? { ...link, title: t('Home') } : link
        )

  useEffect(() => {
    const previousTitle = document.title
    document.title = siteName
    return () => {
      document.title = previousTitle
    }
  }, [siteName])

  return (
    <PublicLayout
      showMainContainer={false}
      siteName={usesDefaultBrand ? undefined : siteName}
      logo={
        usesDefaultBrand ? undefined : (
          <BrandLogo src={logo} className='size-7 object-contain' />
        )
      }
      navLinks={navLinks}
      showNotifications={false}
      showAuthButtons={!isHome || signedIn}
      headerProps={{
        useDynamicNavLinks: false,
        rightContent: isHome ? props.homeAction : undefined,
        className: isHome
          ? 'forge-public-header'
          : 'sticky top-0 border-b bg-background',
      }}
    >
      {/* Keep page controls below the full-screen header navigation. */}
      <div
        className={`forge-surface relative z-0${isHome ? '' : ' min-h-svh'}`}
        data-home={isHome}
      >
        {props.children}
      </div>
    </PublicLayout>
  )
}
