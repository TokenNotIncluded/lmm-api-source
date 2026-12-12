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
  Clock,
  Keyboard,
  Laptop,
  Moon,
  Sun,
} from 'lucide-react'
import React from 'react'
import { useTranslation } from 'react-i18next'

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
      title={t('Search')}
      description={t('Type a command or search...')}
    >
      <Command className='[&_[cmdk-item]]:min-h-11'>
        <CommandInput placeholder={t('Type a command or search...')} />
        <ConsoleCommands />
      </Command>
    </CommandDialog>
  )
}

function ConsoleCommands() {
  const { t } = useTranslation()
  const filtering = useCommandState((state) => state.search.trim().length > 0)
  const navigate = useNavigate()
  const { setTheme } = useTheme()
  const { setOpen } = useSearch()
  const { openPanel } = useModelPlaza()
  const quickSwitch = useQuickSwitch()
  const signedInUser = useAuthStore((state) => state.auth.user)
  // Search must respect the same role and module filters as the visible sidebar.
  const navGroups = useRootSidebarNavigation()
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
    <CommandList className='max-h-[min(28rem,60dvh)]'>
      <CommandEmpty>{t('No results found.')}</CommandEmpty>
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
                  <span className='min-w-0 break-words'>{navItem.title}</span>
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
      <CommandSeparator />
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
        <CommandItem onSelect={() => runCommand(() => setTheme('light'))}>
          <Sun /> <span>{t('Light')}</span>
        </CommandItem>
        <CommandItem onSelect={() => runCommand(() => setTheme('dark'))}>
          <Moon className='scale-90' />
          <span>{t('Dark')}</span>
        </CommandItem>
        <CommandItem onSelect={() => runCommand(() => setTheme('system'))}>
          <Laptop />
          <span>{t('System')}</span>
        </CommandItem>
      </CommandGroup>
    </CommandList>
  )
}
