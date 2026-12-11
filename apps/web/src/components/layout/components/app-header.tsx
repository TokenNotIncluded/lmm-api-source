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
import { Link, type LinkProps } from '@tanstack/react-router'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { ConfigDrawer } from '@/components/config-drawer'
import { LanguageSwitcher } from '@/components/language-switcher'
import { NotificationPopover } from '@/components/notification-popover'
import { ProfileDropdown } from '@/components/profile-dropdown'
import { Button } from '@/components/ui/button'
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from '@/components/ui/tooltip'
import { useIsMobile } from '@/hooks/use-mobile'
import { useNotifications } from '@/hooks/use-notifications'
import { useTopNavLinks } from '@/hooks/use-top-nav-links'

import { AccountBalanceBadge } from './account-balance-badge'
import { Header } from './header'
import { HeaderTools, type HeaderTool } from './header-tools'
import { StoreIcon } from './store-icon'
import { SystemBrand } from './system-brand'
import { TopNav } from './top-nav'

type AppHeaderProps = {
  showTopNav?: boolean
  leftContent?: React.ReactNode
  rightContent?: React.ReactNode
  showNotifications?: boolean
  showConfigDrawer?: boolean
  showSidebarTrigger?: boolean
  showProfileDropdown?: boolean
  /** The console puts the brand and low-frequency preferences in its sidebar. */
  showBrand?: boolean
  showLanguageSwitcher?: boolean
  /** Persistent account balance and wallet entry. */
  showBalanceBadge?: boolean
  /** Public community shop entry; available before console activation. */
  showStore?: boolean
}

export function AppHeader({
  showTopNav = true,
  leftContent,
  rightContent,
  showNotifications = true,
  showConfigDrawer = true,
  showSidebarTrigger = true,
  showProfileDropdown = true,
  showBrand = true,
  showLanguageSwitcher = true,
  showBalanceBadge = true,
  showStore = true,
}: AppHeaderProps) {
  const dynamicLinks = useTopNavLinks()
  const links = dynamicLinks
  const { t } = useTranslation()
  const notifications = useNotifications()
  const isMobile = useIsMobile()
  const tools: HeaderTool[] = []
  if (showStore) {
    tools.push({
      id: 'store',
      label: t('Shop'),
      content: (
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                variant='ghost'
                size='icon'
                className='size-11 rounded-lg md:size-8'
                render={<Link to={'/store' as LinkProps['to']} />}
                aria-label={t('Open shop')}
                title={t('Open shop')}
                data-testid='header-store-link'
              />
            }
          >
            <StoreIcon aria-hidden='true' />
          </TooltipTrigger>
          <TooltipContent side='bottom'>{t('Shop')}</TooltipContent>
        </Tooltip>
      ),
    })
  }
  if (showNotifications) {
    tools.push({
      id: 'notifications',
      label: t('Notifications'),
      content: (
        <NotificationPopover
          open={notifications.popoverOpen}
          onOpenChange={notifications.setPopoverOpen}
          unreadCount={notifications.unreadCount}
          activeTab={notifications.activeTab}
          onTabChange={notifications.setActiveTab}
          notice={notifications.notice}
          announcements={notifications.announcements}
          ratioFeed={notifications.ratioFeed}
          bountyTips={notifications.bountyTips}
          loading={notifications.loading}
        />
      ),
    })
  }
  if (showLanguageSwitcher) {
    tools.push({
      id: 'language',
      label: t('Language'),
      content: <LanguageSwitcher />,
    })
  }
  if (showConfigDrawer) {
    tools.push({
      id: 'appearance',
      label: t('Theme'),
      content: <ConfigDrawer />,
    })
  }
  if (showProfileDropdown) {
    tools.push({
      id: 'profile',
      label: t('Profile'),
      content: <ProfileDropdown />,
    })
  }

  const compactTools = isMobile && tools.length > 1
  const [previousCompactTools, setPreviousCompactTools] = useState(compactTools)
  // Reset owned state before moving controls. An unmount effect is too late:
  // the new notification popup would first mount open, then race its exit.
  if (previousCompactTools !== compactTools) {
    setPreviousCompactTools(compactTools)
    notifications.closePopover()
  }

  return (
    <Header showSidebarTrigger={showSidebarTrigger}>
      {showBrand && <SystemBrand variant='inline' />}
      {leftContent ? (
        <div className='ms-1 flex min-w-0 flex-1 items-center md:ms-2 md:flex-initial'>
          {leftContent}
        </div>
      ) : null}
      {showTopNav && (
        <div className='mx-auto hidden min-w-0 flex-1 justify-center px-4 lg:flex'>
          <TopNav
            links={links}
            className='max-h-11 min-w-0 [scrollbar-width:none] overflow-x-auto p-1 whitespace-nowrap [&::-webkit-scrollbar]:hidden'
            aria-label={t('Header navigation')}
          />
        </div>
      )}
      {rightContent ?? (
        <div className='ms-auto flex max-w-full min-w-0 flex-wrap items-center justify-end gap-1 md:gap-2'>
          {showTopNav && (
            <div className='lg:hidden'>
              <TopNav links={links} aria-label={t('Header navigation')} />
            </div>
          )}
          {showBalanceBadge && <AccountBalanceBadge compactMobile />}
          <div
            data-feedback-fallback=''
            className='flex shrink-0 empty:hidden md:[&_button]:size-8'
          />
          <HeaderTools
            items={tools}
            compact={compactTools}
            onDismiss={() => notifications.setPopoverOpen(false)}
            unreadCount={showNotifications ? notifications.unreadCount : 0}
          />
        </div>
      )}
    </Header>
  )
}
