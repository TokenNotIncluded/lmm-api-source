/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { Link, useLocation, type LinkProps } from '@tanstack/react-router'
import {
  ChartNoAxesCombined,
  KeyRound,
  Menu,
  ScrollText,
  Wallet,
} from 'lucide-react'
import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { useSidebar } from '@/components/ui/sidebar'
import { useRootSidebarNavigation } from '@/hooks/use-sidebar-view'

import { findConsoleNavItem } from '../lib/console-navigation'
import { ConsoleNavigationMarker } from './console-navigation-marker'

const destinations = [
  { url: '/dashboard/overview', icon: ChartNoAxesCombined },
  { url: '/keys', icon: KeyRound },
  { url: '/usage-logs/common', icon: ScrollText },
  { url: '/wallet', icon: Wallet },
] as const

/** The rail occupies layout space; it never covers forms, tables or save actions. */
export function ConsoleMobileDock() {
  const { t } = useTranslation()
  const selectionId = useId()
  const { isMobile, setOpenMobile } = useSidebar()
  const navGroups = useRootSidebarNavigation()
  const pathname = useLocation({ select: (location) => location.pathname })
  if (!isMobile) return null

  const current = findConsoleNavItem(navGroups, pathname)
  return (
    <nav className='console-mobile-dock' aria-label={t('Quick navigation')}>
      {destinations.map(({ url, icon: Icon }) => {
        const item = findConsoleNavItem(navGroups, url)
        if (item?.url !== url || item.disabled) return null
        return (
          <Link
            key={url}
            className='relative'
            to={url as LinkProps['to']}
            aria-label={item.title}
            aria-current={current === item ? 'page' : undefined}
          >
            <Icon aria-hidden='true' className='size-5' />
            <span>{url === '/usage-logs/common' ? t('Logs') : item.title}</span>
            {current === item && (
              <ConsoleNavigationMarker
                surface='dock'
                selectionId={selectionId}
              />
            )}
          </Link>
        )
      })}
      <button
        type='button'
        onClick={() => setOpenMobile(true)}
        aria-haspopup='dialog'
      >
        <Menu aria-hidden='true' className='size-5' />
        <span>{t('More')}</span>
      </button>
    </nav>
  )
}
