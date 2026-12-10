/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { Link } from '@tanstack/react-router'
import { ChevronRight } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { SectionPageLayout } from '@/components/layout'
import { getSystemSettingsNavGroups } from '@/components/layout/config/system-settings.config'
import { useCapabilityFreshness } from '@/hooks/use-capability-freshness'
import { ROLE } from '@/lib/roles'
import { useAuthStore } from '@/stores/auth-store'

import { SettingsSearch } from './components/settings-search'
import { useSystemOptions } from './hooks/use-system-options'
import { settingsDestination } from './utils/settings-search-index'

import './components/settings-workspace.css'

export function SettingsOverview() {
  const { t } = useTranslation()
  const role = useAuthStore((state) => state.auth.user?.role ?? ROLE.GUEST)
  const isRoot = role === ROLE.SUPER_ADMIN
  const options = useSystemOptions(isRoot, false, 'session')
  const phase = useCapabilityFreshness(options)
  const groups = getSystemSettingsNavGroups(
    t,
    role,
    'core',
    isRoot && phase === 'fresh' ? options.data : undefined
  ).flatMap((group) => group.items)

  return (
    <SectionPageLayout className='settings-workspace settings-overview'>
      <SectionPageLayout.Title>{t('Core Settings')}</SectionPageLayout.Title>
      <SectionPageLayout.Actions>
        <SettingsSearch />
      </SectionPageLayout.Actions>
      <SectionPageLayout.Content>
        <div className='settings-directory'>
          {groups.map((group) => {
            const Icon = group.icon
            return (
              <section key={group.title} className='settings-directory-group'>
                <h2 className='flex min-h-11 items-center gap-2 text-sm font-semibold [overflow-wrap:anywhere]'>
                  {Icon && (
                    <Icon
                      aria-hidden='true'
                      className='text-muted-foreground size-4 shrink-0'
                    />
                  )}
                  {group.title}
                </h2>
                <ul className='settings-directory-links'>
                  {group.items?.map((item) => {
                    if (!item.url) return null
                    return (
                      <li key={item.url}>
                        <Link
                          {...settingsDestination(item.url)}
                          className='group hover:bg-muted hover:text-primary focus-visible:text-primary focus-visible:ring-ring flex min-h-11 items-center justify-between gap-3 rounded-md px-3 py-2 text-sm [overflow-wrap:anywhere] focus-visible:ring-2'
                        >
                          <span>{item.title}</span>
                          <ChevronRight
                            aria-hidden='true'
                            className='size-4 shrink-0 opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100 [@media(hover:none)]:opacity-60'
                          />
                        </Link>
                      </li>
                    )
                  })}
                </ul>
              </section>
            )
          })}
          {groups.length === 0 && (
            <p role='status' className='text-muted-foreground text-sm'>
              {t('No settings found')}
            </p>
          )}
        </div>
      </SectionPageLayout.Content>
    </SectionPageLayout>
  )
}
