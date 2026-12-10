/*
Copyright (C) 2026 LIghtJUNction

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

*/

import { Link, useLocation } from '@tanstack/react-router'
import {
  ChevronRight,
  ChevronUp,
  CoinsIcon,
  Ellipsis,
  PlusIcon,
  Search,
} from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { ConfigDrawer } from '@/components/config-drawer'
import { LanguageSwitcher } from '@/components/language-switcher'
import { Button } from '@/components/ui/button'
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from '@/components/ui/collapsible'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import {
  SidebarFooter,
  SidebarGroup,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  useSidebar,
} from '@/components/ui/sidebar'
import { useSearch } from '@/context/search-provider'
import {
  nativeCreditDisplay,
  walletProjection,
} from '@/features/wallet/lib/wallet-projection'
import { walletReferenceValue } from '@/features/wallet/lib/wallet-reference'
import { useRootSidebarNavigation } from '@/hooks/use-sidebar-view'
import { useTopNavLinks } from '@/hooks/use-top-nav-links'
import { useWalletCurrency } from '@/hooks/use-wallet-currency'
import { toIntlLocale } from '@/i18n/languages'
import { formatQuota } from '@/lib/format'
import { useAuthStore } from '@/stores/auth-store'

import { defaultTopNavLinks } from '../config/top-nav.config'
import {
  getConsolePageTitle,
  getConsoleSiteLinks,
} from '../lib/console-navigation'
import { checkIsActive } from '../lib/url-utils'
import type { NavGroup as NavGroupProps } from '../types'
import { NavGroup } from './nav-group'

export function ConsoleLocation() {
  const { t } = useTranslation()
  const href = useLocation({ select: (location) => location.href })
  const navGroups = useRootSidebarNavigation()
  const { setOpen } = useSearch()
  const title = getConsolePageTitle(navGroups, href) ?? t('Console')
  return (
    <>
      {title !== t('Console') && (
        <span className='text-muted-foreground hidden items-center gap-2 pe-2 text-sm lg:flex'>
          {t('Console')}
          <ChevronRight
            className='size-3.5 rtl:rotate-180'
            aria-hidden='true'
          />
        </span>
      )}
      <span
        className='hidden min-w-0 truncate text-sm font-medium md:block'
        data-testid='console-location'
        title={title}
      >
        {title}
      </span>
      <Button
        type='button'
        variant='ghost'
        className='text-muted-foreground h-11 min-w-11 shrink gap-2 px-2 md:hidden'
        aria-label={t('Search')}
        aria-haspopup='dialog'
        onClick={() => setOpen(true)}
      >
        <Search aria-hidden='true' />
        <span className='truncate max-[365px]:sr-only'>{t('Search')}</span>
      </Button>
    </>
  )
}

export function ConsoleSearch() {
  const { t } = useTranslation()
  const { setOpen } = useSearch()
  const { setOpenMobile } = useSidebar()
  return (
    <SidebarMenu>
      <SidebarMenuItem>
        <SidebarMenuButton
          tooltip={t('Search')}
          className='console-search text-muted-foreground bg-background h-10 rounded-lg'
          aria-keyshortcuts='Control+k Meta+k'
          onClick={() => {
            setOpenMobile(false)
            setOpen(true)
          }}
        >
          <Search aria-hidden='true' />
          <span className='min-w-0 flex-1 truncate'>{t('Search')}</span>
          <kbd
            className='text-muted-foreground bg-muted hidden shrink-0 rounded-md px-1.5 py-1 font-mono text-[10px] leading-none font-normal group-data-[collapsible=icon]:hidden md:inline'
            aria-hidden='true'
          >
            {typeof navigator !== 'undefined' &&
            /Mac|iPhone|iPad/.test(navigator.platform)
              ? '⌘ K'
              : 'Ctrl K'}
          </kbd>
        </SidebarMenuButton>
      </SidebarMenuItem>
    </SidebarMenu>
  )
}

export function ConsoleNavSection({ group }: { group: NavGroupProps }) {
  const { state, isMobile } = useSidebar()
  const href = useLocation({ select: (location) => location.href })
  const pathname = href.split(/[?#]/)[0]
  const active =
    group.items.some((item) => checkIsActive(href, item)) ||
    Boolean(getConsolePageTitle([group], href))
  const [choice, setChoice] = useState<{
    pathname: string
    open: boolean
  } | null>(null)
  const open = choice?.pathname === pathname ? choice.open : active
  const Icon = group.items.find((item) => item.icon)?.icon
  const hasUnread = group.items.some((item) => Boolean(item.badge))

  // The optional icon rail keeps the existing tooltips and nested dropdowns.
  if (state === 'collapsed' && !isMobile) return <NavGroup {...group} />

  return (
    <Collapsible
      open={open}
      onOpenChange={(nextOpen) => setChoice({ pathname, open: nextOpen })}
      className='group/section px-2 py-0.5'
      data-testid={`console-section-${group.id}`}
    >
      <SidebarMenu>
        <SidebarMenuItem>
          <CollapsibleTrigger
            render={<SidebarMenuButton isActive={active} />}
            className='group/section-trigger h-11 md:h-9'
          >
            {Icon && <Icon aria-hidden='true' />}
            <span className='min-w-0 flex-1 truncate'>{group.title}</span>
            {hasUnread && (
              <span
                className='bg-primary size-1.5 shrink-0 rounded-full'
                aria-hidden='true'
              />
            )}
            <ChevronRight
              aria-hidden='true'
              className='size-3.5 shrink-0 transition-transform duration-150 group-data-[panel-open]/section-trigger:rotate-90 motion-reduce:transition-none'
            />
          </CollapsibleTrigger>
          <CollapsibleContent className='CollapsibleContent [&_[data-slot=sidebar-group-label]]:hidden'>
            <NavGroup {...group} />
          </CollapsibleContent>
        </SidebarMenuItem>
      </SidebarMenu>
    </Collapsible>
  )
}

/**
 * Persistent balance + top-up entry for the sidebar footer.
 *
 * The header badge is the primary entry; this mirrors it at the end of the
 * navigation rail so the affordance survives a collapsed, icon-only sidebar
 * (where the tooltip carries the same text).
 */
export function ConsoleBalanceEntry() {
  const { t, i18n } = useTranslation()
  const { config, currency } = useWalletCurrency()
  const { setOpenMobile } = useSidebar()
  const user = useAuthStore((state) => state.auth.user)
  const projection = walletProjection(user)
  const balance = projection.native
    ? nativeCreditDisplay(projection.available, t('Credits'), t('Unknown'))
    : formatQuota(
        Math.max(
          0,
          user?.financial_projection_available === false
            ? 0
            : (user?.quota ?? 0)
        )
      )
  const walletAction = projection.native ? t('Wallet') : t('Top up')
  const reference = walletReferenceValue(
    projection.available,
    currency,
    config,
    toIntlLocale(i18n.resolvedLanguage || i18n.language)
  )
  const visibleBalance = reference ? `≈ ${reference}` : balance
  const description = reference
    ? `${t('Reference value')}: ${reference} · ${t('Balance')}: ${balance}`
    : `${t('Balance')}: ${balance}`

  return (
    <SidebarMenu>
      <SidebarMenuItem>
        <SidebarMenuButton
          tooltip={`${description} · ${walletAction}`}
          aria-label={`${description} · ${walletAction}`}
          className='bg-background/70 h-auto rounded-lg'
          onClick={() => setOpenMobile(false)}
          render={<Link to='/wallet' />}
        >
          <CoinsIcon aria-hidden='true' />
          <span className='min-w-0 flex-1 group-data-[collapsible=icon]:hidden'>
            <span className='text-muted-foreground block truncate text-xs'>
              {reference ? t('Reference value') : t('Balance')}
            </span>
            <span className='block truncate font-medium tabular-nums'>
              {visibleBalance}
            </span>
          </span>
          {!projection.native && (
            <PlusIcon
              aria-hidden='true'
              className='text-muted-foreground size-3.5 shrink-0'
            />
          )}
          <span className='sr-only'>{walletAction}</span>
        </SidebarMenuButton>
      </SidebarMenuItem>
    </SidebarMenu>
  )
}

export function ConsoleSidebarFooter({ groups }: { groups: NavGroupProps[] }) {
  const { t } = useTranslation()
  const { setOpenMobile } = useSidebar()
  const dynamicLinks = useTopNavLinks()
  const links = groups.some((group) => group.id === 'onboarding')
    ? []
    : getConsoleSiteLinks(
        dynamicLinks.length ? dynamicLinks : defaultTopNavLinks,
        groups
      )

  return (
    <SidebarFooter className='border-sidebar-border/60 gap-1.5 border-t p-2 pb-[max(0.5rem,env(safe-area-inset-bottom))]'>
      {groups.some((group) => group.id === 'onboarding') ? null : (
        <ConsoleBalanceEntry />
      )}
      {links.length > 0 && (
        <SidebarGroup className='p-0'>
          <SidebarMenu>
            <SidebarMenuItem>
              <DropdownMenu modal={false}>
                <DropdownMenuTrigger
                  render={
                    <SidebarMenuButton
                      tooltip={t('More')}
                      className='bg-background/70 h-9 rounded-lg'
                    />
                  }
                >
                  <Ellipsis aria-hidden='true' />
                  <span>{t('More')}</span>
                  <ChevronUp
                    className='text-muted-foreground ms-auto size-3.5 group-data-[collapsible=icon]:hidden'
                    aria-hidden='true'
                  />
                </DropdownMenuTrigger>
                <DropdownMenuContent
                  side='top'
                  align='start'
                  className='min-w-48'
                >
                  {links.map((link) => (
                    <DropdownMenuItem
                      key={`${link.external}:${link.href}`}
                      disabled={link.disabled}
                      onClick={() => setOpenMobile(false)}
                      render={
                        link.external ? (
                          <a
                            href={link.href}
                            target='_blank'
                            rel='noopener noreferrer'
                          />
                        ) : (
                          <Link to={link.href} disabled={link.disabled} />
                        )
                      }
                    >
                      {link.title}
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuContent>
              </DropdownMenu>
            </SidebarMenuItem>
          </SidebarMenu>
        </SidebarGroup>
      )}
      <div className='flex min-w-0 items-center gap-1 rounded-lg px-0.5 py-1 group-data-[collapsible=icon]:justify-center'>
        <ConfigDrawer sidebarAction />
        <div className='shrink-0 group-data-[collapsible=icon]:hidden'>
          <LanguageSwitcher />
        </div>
      </div>
    </SidebarFooter>
  )
}
