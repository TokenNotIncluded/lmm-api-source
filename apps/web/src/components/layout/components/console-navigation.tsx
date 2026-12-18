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
  ArrowLeftRight,
  ChevronRight,
  ChevronsUpDown,
  ChevronUp,
  CoinsIcon,
  Ellipsis,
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
import { useRootSidebarNavigation } from '@/hooks/use-sidebar-view'
import { useTopNavLinks } from '@/hooks/use-top-nav-links'

import { defaultTopNavLinks } from '../config/top-nav.config'
import {
  findConsoleNavItem,
  getConsolePageTitle,
  getConsoleSiteLinks,
  recentConsoleDestinations,
} from '../lib/console-navigation'
import { checkIsActive } from '../lib/url-utils'
import type { NavGroup as NavGroupProps } from '../types'
import { NavGroup } from './nav-group'
import { useQuickSwitch } from './quick-switch-provider'
import { useAccountBalance } from './use-account-balance'

export function ConsoleLocation() {
  const { t } = useTranslation()
  const href = useLocation({ select: (location) => location.href })
  const navGroups = useRootSidebarNavigation()
  const { setOpen } = useSearch()
  const { recentRoutes, runNavigationShortcut } = useQuickSwitch()
  const previous = recentConsoleDestinations(navGroups, recentRoutes)[0]?.item
  const previousUrl = previous?.url
  const current = findConsoleNavItem(navGroups, href)
  const title = current?.title ?? t('Console')
  const overview = findConsoleNavItem(navGroups, '/dashboard/overview')
  return (
    <>
      {title !== t('Console') && (
        <span className='text-muted-foreground hidden items-center gap-2 pe-2 text-sm lg:flex'>
          {overview?.url === '/dashboard/overview' &&
          !overview.disabled &&
          overview !== current ? (
            <Link
              to='/dashboard/$section'
              params={{ section: 'overview' }}
              className='hover:text-foreground flex min-h-11 items-center rounded-sm underline-offset-4 hover:underline'
            >
              {t('Console')}
            </Link>
          ) : (
            t('Console')
          )}
          <ChevronRight
            className='size-3.5 rtl:rotate-180'
            aria-hidden='true'
          />
        </span>
      )}
      <Button
        type='button'
        variant='ghost'
        className='hidden min-w-0 shrink gap-1.5 px-2 md:flex'
        title={t('Quick navigation')}
        aria-haspopup='dialog'
        aria-keyshortcuts='Control+k Meta+k'
        onClick={() => setOpen(true)}
      >
        <span
          className='min-w-0 truncate'
          data-testid='console-location'
          title={title}
        >
          {title}
        </span>
        <ChevronsUpDown
          aria-hidden='true'
          className='text-muted-foreground size-3.5'
        />
      </Button>
      {previous && previousUrl && (
        <Button
          type='button'
          variant='ghost'
          className='text-muted-foreground hover:text-foreground ms-2 hidden max-w-52 min-w-0 shrink gap-2 px-2 text-sm font-normal xl:flex'
          title={previous.title}
          onClick={() => runNavigationShortcut(previousUrl)}
        >
          <ArrowLeftRight aria-hidden='true' className='size-3.5' />
          <span className='sr-only'>{t('Recently visited')}</span>
          <span className='min-w-0 truncate'>{previous.title}</span>
        </Button>
      )}
      <Button
        type='button'
        variant='ghost'
        className='text-muted-foreground h-11 min-w-11 shrink gap-2 px-2 md:hidden'
        aria-label={t('Search')}
        title={t('Search')}
        aria-haspopup='dialog'
        onClick={() => setOpen(true)}
      >
        <Search aria-hidden='true' />
        <span className='min-w-0 truncate max-[365px]:sr-only'>{title}</span>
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
 * Persistent balance and wallet entry for the sidebar footer.
 *
 * The header badge is the primary entry; this mirrors it at the end of the
 * navigation rail so the affordance survives a collapsed, icon-only sidebar
 * (where the tooltip carries the same text).
 */
export function ConsoleBalanceEntry() {
  const { setOpenMobile } = useSidebar()
  const { balanceLabel, description, visibleBalance, walletAction } =
    useAccountBalance()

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
              {balanceLabel}
            </span>
            <span className='block truncate font-medium tabular-nums'>
              {visibleBalance}
            </span>
          </span>
          <span className='sr-only'>{walletAction}</span>
        </SidebarMenuButton>
      </SidebarMenuItem>
    </SidebarMenu>
  )
}

export function ConsoleSidebarFooter({ groups }: { groups: NavGroupProps[] }) {
  const { t } = useTranslation()
  const { isMobile, state, setOpenMobile } = useSidebar()
  const dynamicLinks = useTopNavLinks()
  const onboarding = groups.some((group) => group.id === 'onboarding')
  const links = onboarding
    ? []
    : getConsoleSiteLinks(
        dynamicLinks.length ? dynamicLinks : defaultTopNavLinks,
        groups
      )

  return (
    <SidebarFooter className='gap-1.5 p-2 pb-[max(0.5rem,env(safe-area-inset-bottom))]'>
      {!onboarding && (isMobile || state === 'collapsed') && (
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
                      className='h-9 rounded-lg'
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
