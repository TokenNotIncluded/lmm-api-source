/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { Link } from '@tanstack/react-router'
import { ChevronRight, Search, X } from 'lucide-react'
import { useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionPageLayout } from '@/components/layout'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

import { useSettingsIndex } from './hooks/use-settings-index'
import {
  countSettingsEntries,
  searchSettings,
  settingsDestination,
} from './utils/settings-search-index'

import './components/settings-workspace.css'

export function SettingsOverview() {
  const { t } = useTranslation()
  const index = useSettingsIndex()
  const [query, setQuery] = useState('')
  const input = useRef<HTMLInputElement>(null)
  const groups = useMemo(() => searchSettings(index, query), [index, query])
  const count = countSettingsEntries(groups)

  return (
    <SectionPageLayout className='settings-workspace settings-overview'>
      <SectionPageLayout.Title>{t('Core Settings')}</SectionPageLayout.Title>
      <SectionPageLayout.Actions>
        <div className='settings-directory-filter relative'>
          <Search
            className='text-muted-foreground pointer-events-none absolute start-3 top-1/2 size-4 -translate-y-1/2'
            aria-hidden='true'
          />
          <Input
            ref={input}
            role='searchbox'
            inputMode='search'
            enterKeyHint='search'
            autoComplete='off'
            spellCheck={false}
            aria-label={t('Search settings')}
            aria-controls='settings-directory'
            placeholder={t('Search settings')}
            className='ps-10 pe-12'
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return
              if (event.key === 'Escape') setQuery('')
              if (event.key === 'Enter') event.currentTarget.blur()
            }}
          />
          {query && (
            <Button
              type='button'
              variant='ghost'
              size='icon'
              className='text-muted-foreground absolute end-0 top-0 size-11'
              aria-label={t('Clear search')}
              onClick={() => {
                setQuery('')
                input.current?.focus()
              }}
            >
              <X aria-hidden='true' className='size-4' />
            </Button>
          )}
        </div>
      </SectionPageLayout.Actions>
      <SectionPageLayout.Content>
        <div id='settings-directory' className='settings-directory'>
          <p
            role='status'
            className='text-muted-foreground text-sm tabular-nums'
          >
            {count ? (
              <>
                {t('Total')} · {count}
              </>
            ) : (
              t('No settings found')
            )}
          </p>
          {groups.map((group) => {
            const Icon = group.icon
            return (
              <section key={group.section} className='settings-directory-group'>
                <h2 className='flex min-h-11 items-center gap-2 text-sm font-semibold [overflow-wrap:anywhere]'>
                  {Icon && (
                    <Icon
                      aria-hidden='true'
                      className='text-primary size-4 shrink-0'
                    />
                  )}
                  {group.section}
                </h2>
                <ul className='settings-directory-links'>
                  {group.entries.map((item) => (
                    <li key={item.url}>
                      <Link
                        {...settingsDestination(item.url)}
                        className='group hover:bg-muted hover:text-primary focus-visible:text-primary focus-visible:ring-ring flex min-h-11 items-center justify-between gap-3 rounded-md px-3 py-2 text-sm [overflow-wrap:anywhere] focus-visible:ring-2'
                      >
                        <span>{item.section}</span>
                        <ChevronRight
                          aria-hidden='true'
                          className='size-4 shrink-0 opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100 [@media(hover:none)]:opacity-60'
                        />
                      </Link>
                    </li>
                  ))}
                </ul>
              </section>
            )
          })}
        </div>
      </SectionPageLayout.Content>
    </SectionPageLayout>
  )
}
