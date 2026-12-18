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
import { useNavigate } from '@tanstack/react-router'
import { useCommandState } from 'cmdk'
import {
  ArrowRight,
  ChevronRight,
  CircleX,
  Clock,
  Keyboard,
  Laptop,
  Moon,
  Sun,
} from 'lucide-react'
import React from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import {
  Command,
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
  CommandShortcut,
} from '@/components/ui/command'
import { useModelPlaza } from '@/context/model-plaza-provider'
import { useSearch } from '@/context/search-provider'
import { useTheme } from '@/context/theme-provider'
import { useRootSidebarNavigation } from '@/hooks/use-sidebar-view'
import appI18n from '@/i18n/config'
import {
  INTERFACE_LANGUAGE_OPTIONS,
  normalizeInterfaceLanguage,
} from '@/i18n/languages'
import { api } from '@/lib/api'
import { useAuthStore } from '@/stores/auth-store'

import { useQuickSwitch } from './layout/components/quick-switch-provider'
import { recentConsoleDestinations } from './layout/lib/console-navigation'
import { onPaletteOpenRequest } from './layout/lib/quick-switch-events'
import type { NavGroup } from './layout/types'

export function CommandMenu() {
  const { t } = useTranslation()
  const { open, setOpen } = useSearch()
  // Other shell surfaces (sidebar, shortcut sheet) ask for the palette by event
  // so they never need to import the search context.
  React.useEffect(() => onPaletteOpenRequest(() => setOpen(true)), [setOpen])

  return (
    <CommandDialog
      modal
      open={open}
      onOpenChange={setOpen}
      className='sm:max-w-xl'
      showCloseButton
      title={t('Search')}
      description={t('Type a command or search...')}
    >
      <ConsolePalette />
    </CommandDialog>
  )
}

type Scope = 'all' | 'admin' | 'actions'

function ConsolePalette() {
  const { t } = useTranslation()
  const input = React.useRef<HTMLInputElement>(null)
  const [scope, setScope] = React.useState<{ id: Scope; query?: string }>({
    id: 'all',
  })
  // Start from the same role, module and capability filters as the sidebar.
  const navGroups = useRootSidebarNavigation()
  const admin = navGroups.find(
    (group) => group.id === 'admin' && group.items.length
  )
  const activeScope = scope.id === 'admin' && !admin ? 'all' : scope.id
  const scopes: { id: Scope; label: string }[] = [
    { id: 'all', label: t('All') },
  ]
  if (admin) scopes.push({ id: 'admin', label: t('Administration') })
  scopes.push({ id: 'actions', label: t('Quick actions') })

  // Reset cmdk's active option and scroll on a scope change. The previous
  // selection can disappear entirely, but the search text should survive.
  return (
    <Command
      key={activeScope}
      label={t('Search')}
      loop
      className='[&_[cmdk-item][aria-selected=true]]:bg-primary/10 [&_[cmdk-item][aria-selected=true]]:text-primary [&_[cmdk-item]]:min-h-11'
    >
      <PaletteInput input={input} initialQuery={scope.query} />
      <div
        role='group'
        aria-label={t('Search')}
        className='border-border/60 flex shrink-0 items-stretch gap-1 border-b p-1.5 sm:gap-2 sm:p-2'
      >
        {scopes.map(({ id, label }) => (
          <Button
            key={id}
            type='button'
            size='sm'
            variant={activeScope === id ? 'secondary' : 'ghost'}
            aria-pressed={activeScope === id}
            className='text-muted-foreground aria-pressed:text-foreground h-auto min-h-11 min-w-0 shrink px-2 py-1 text-xs break-words whitespace-normal md:min-h-8 md:px-3'
            onKeyDown={(event) => {
              // Let the focused button handle Enter instead of selecting a result.
              if (event.key === 'Enter') event.stopPropagation()
            }}
            onClick={() => {
              if (activeScope === id) input.current?.focus()
              else setScope({ id, query: input.current?.value ?? '' })
            }}
          >
            {label}
          </Button>
        ))}
      </div>
      <ConsoleCommands
        navGroups={
          activeScope === 'actions'
            ? []
            : activeScope === 'admin' && admin
              ? [admin]
              : navGroups
        }
        showActions={activeScope !== 'admin'}
      />
    </Command>
  )
}

// Keep query changes local so typing doesn't rebuild the command tree.
function PaletteInput({
  input,
  initialQuery,
}: {
  input: React.RefObject<HTMLInputElement | null>
  initialQuery?: string
}) {
  const { t } = useTranslation()
  const [query, setQuery] = React.useState(initialQuery ?? '')
  return (
    <div className='relative me-11 shrink-0 md:me-9'>
      <CommandInput
        ref={input}
        autoFocus={initialQuery !== undefined}
        value={query}
        onValueChange={setQuery}
        placeholder={t('Type a command or search...')}
        className={query ? 'min-w-0 pe-11' : 'min-w-0'}
      />
      {query && (
        <Button
          size='icon'
          type='button'
          variant='ghost'
          className='text-muted-foreground absolute end-1.5 top-1.5 size-11'
          title={t('Clear search')}
          aria-label={t('Clear search')}
          onKeyDown={(event) => {
            if (event.key === 'Enter') event.stopPropagation()
          }}
          onClick={() => {
            setQuery('')
            input.current?.focus()
          }}
        >
          <CircleX aria-hidden='true' />
        </Button>
      )}
    </div>
  )
}

function ConsoleCommands({
  navGroups,
  showActions,
}: {
  navGroups: NavGroup[]
  showActions: boolean
}) {
  const { t } = useTranslation()
  const filtering = useCommandState((state) => state.search.trim().length > 0)
  const navigate = useNavigate()
  const { setTheme } = useTheme()
  const { setOpen } = useSearch()
  const { openPanel } = useModelPlaza()
  const quickSwitch = useQuickSwitch()
  const signedInUser = useAuthStore((state) => state.auth.user)
  const aliases: Record<string, string[]> = {
    '/channels': [
      t('Channel Management'),
      t('Configuration'),
      t('Routing'),
      t('Auto Sync Upstream Models'),
    ],
    '/ssmcp': [t('Use tools across devices')],
    '/profile': [
      t('Login sessions'),
      t('Passkey'),
      t('Review and sign out devices currently using your account.'),
    ],
  }
  const currentLanguage = normalizeInterfaceLanguage(appI18n.language)

  const runCommand = (command: () => unknown) => {
    setOpen(false)
    command()
  }

  const recentEntries = filtering
    ? []
    : recentConsoleDestinations(navGroups, quickSwitch.recentRoutes)
  const shortcutHint = (url?: string) => {
    if (!url) return null
    const shortcut = quickSwitch.shortcuts.find((entry) => entry.to === url)
    return (
      shortcut && (
        <CommandShortcut
          className='hidden shrink-0 gap-1 font-mono tracking-normal sm:flex'
          dir='ltr'
        >
          {shortcut.keys.map((key) => (
            <kbd
              key={key}
              className='bg-background/75 rounded px-1.5 py-0.5 text-center'
            >
              {key}
            </kbd>
          ))}
        </CommandShortcut>
      )
    )
  }

  // Mirrors the header language switcher: switch immediately, persist best-effort.
  const changeLanguage = async (code: string) => {
    await appI18n.changeLanguage(code)
    if (signedInUser) {
      try {
        await api.put('/api/user/self', { language: code })
      } catch {
        // Best-effort persistence; don't block the UI on failure
      }
    }
  }

  return (
    <CommandList
      label={t('Quick navigation')}
      className='h-[min(26rem,55dvh)] max-h-none flex-initial'
    >
      <CommandEmpty>
        <span role='status'>{t('No results found.')}</span>
      </CommandEmpty>
      {recentEntries.length > 0 && (
        <>
          <CommandGroup heading={t('Recently visited')}>
            {recentEntries.map((entry) => (
              <CommandItem
                key={`recent-${entry.pathname}`}
                value={`recent ${entry.item.title} ${entry.pathname}`}
                onSelect={() =>
                  runCommand(() =>
                    entry.item.interaction === 'model-panel'
                      ? openPanel()
                      : navigate({ to: entry.pathname })
                  )
                }
              >
                <Clock />
                <span>{entry.item.title}</span>
                {shortcutHint(entry.item.url)}
              </CommandItem>
            ))}
          </CommandGroup>
          <CommandSeparator />
        </>
      )}
      {navGroups.map((group) => (
        <CommandGroup key={group.id || group.title} heading={group.title}>
          {group.items.map((navItem, i) => {
            const Icon = navItem.icon ?? ArrowRight
            if (navItem.url) {
              if (recentEntries.some(({ item }) => item.url === navItem.url)) {
                return null
              }
              return (
                <CommandItem
                  key={`${navItem.url}-${i}`}
                  value={`${navItem.title} ${navItem.url}`}
                  keywords={[group.title, ...(aliases[navItem.url] ?? [])]}
                  disabled={navItem.disabled}
                  onSelect={() => {
                    runCommand(() =>
                      navItem.interaction === 'model-panel'
                        ? openPanel()
                        : navigate({ to: navItem.url })
                    )
                  }}
                >
                  <Icon
                    aria-hidden='true'
                    className='text-muted-foreground size-4'
                  />
                  <span className='min-w-0 break-words'>
                    {navItem.title}
                    {(navItem.url === '/ssmcp' ||
                      navItem.url === '/profile') && (
                      <span className='text-muted-foreground mt-0.5 block text-xs font-normal'>
                        {aliases[navItem.url][0]}
                      </span>
                    )}
                  </span>
                  {shortcutHint(navItem.url)}
                </CommandItem>
              )
            }

            return navItem.items?.map((subItem, i) => {
              if (recentEntries.some(({ item }) => item.url === subItem.url)) {
                return null
              }
              const SubIcon = subItem.icon ?? Icon
              return (
                <CommandItem
                  key={`${navItem.title}-${subItem.url}-${i}`}
                  value={`${navItem.title} ${subItem.title} ${subItem.url}`}
                  keywords={[
                    group.title,
                    ...(subItem.url ? (aliases[subItem.url] ?? []) : []),
                  ]}
                  disabled={navItem.disabled || subItem.disabled}
                  onSelect={() => {
                    runCommand(() =>
                      subItem.interaction === 'model-panel'
                        ? openPanel()
                        : navigate({ to: subItem.url })
                    )
                  }}
                >
                  <SubIcon
                    aria-hidden='true'
                    className='text-muted-foreground size-4'
                  />
                  <span className='text-muted-foreground min-w-0 break-words'>
                    {navItem.title}
                  </span>
                  <ChevronRight
                    aria-hidden='true'
                    className='text-muted-foreground size-3 rtl:rotate-180'
                  />
                  <span className='min-w-0 break-words'>{subItem.title}</span>
                  {shortcutHint(subItem.url)}
                </CommandItem>
              )
            })
          })}
        </CommandGroup>
      ))}
      {showActions && (
        <>
          {navGroups.length > 0 && <CommandSeparator />}
          <CommandGroup heading={t('Quick actions')}>
            <CommandItem
              value={`${t('Keyboard shortcuts')} shortcuts`}
              onSelect={() => runCommand(() => quickSwitch.openShortcuts())}
            >
              <Keyboard />
              <span>{t('Keyboard shortcuts')}</span>
              <CommandShortcut className='hidden sm:inline'>?</CommandShortcut>
            </CommandItem>
          </CommandGroup>
          <CommandSeparator />
          <CommandGroup heading={t('Language')}>
            {INTERFACE_LANGUAGE_OPTIONS.map((language) => (
              <CommandItem
                key={`language-${language.code}`}
                value={`language ${language.label}`}
                keywords={[t('Language')]}
                onSelect={() =>
                  runCommand(() => {
                    void changeLanguage(language.code)
                  })
                }
                aria-current={
                  currentLanguage === language.code ? 'true' : undefined
                }
              >
                <span className='w-4 text-center text-xs'>
                  {currentLanguage === language.code ? '✓' : ''}
                </span>
                <span>{language.label}</span>
              </CommandItem>
            ))}
          </CommandGroup>
          <CommandSeparator />
          <CommandGroup heading={t('Theme')}>
            <CommandItem
              keywords={[t('Theme')]}
              onSelect={() => runCommand(() => setTheme('light'))}
            >
              <Sun /> <span>{t('Light')}</span>
            </CommandItem>
            <CommandItem
              keywords={[t('Theme')]}
              onSelect={() => runCommand(() => setTheme('dark'))}
            >
              <Moon className='scale-90' />
              <span>{t('Dark')}</span>
            </CommandItem>
            <CommandItem
              keywords={[t('Theme')]}
              onSelect={() => runCommand(() => setTheme('system'))}
            >
              <Laptop />
              <span>{t('System')}</span>
            </CommandItem>
          </CommandGroup>
        </>
      )}
    </CommandList>
  )
}
