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
import { getRouteApi } from '@tanstack/react-router'
import { useCallback } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionPageLayout } from '@/components/layout'
import { Button } from '@/components/ui/button'
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { CacheStatsDialog } from '@/features/system-settings/general/channel-affinity/cache-stats-dialog'
import { useAuthStore } from '@/stores/auth-store'

import { UserInfoDialog } from './components/dialogs/user-info-dialog'
import {
  type LogsViewScope,
  UsageLogsProvider,
  useLogsViewScope,
  useUsageLogsContext,
} from './components/usage-logs-provider'
import { UsageLogsTable } from './components/usage-logs-table'
import { NATIVE_LOG_TYPE_FILTERS } from './constants'

const route = getRouteApi('/_authenticated/usage-logs/$section')

function UsageLogsContent() {
  const { t } = useTranslation()
  const navigate = route.useNavigate()
  const {
    archive,
    selectedUserId,
    userInfoDialogOpen,
    setUserInfoDialogOpen,
    affinityTarget,
    affinityDialogOpen,
    setAffinityDialogOpen,
  } = useUsageLogsContext()
  const { canManageScope, viewScope, usageSource, historical, isAdminView } =
    useLogsViewScope()
  const scopedArchive = archive?.isAdmin === isAdminView ? archive : undefined
  const handleViewScopeChange = useCallback(
    (scope: string) => {
      if (scope === 'all' || scope === 'self') {
        void navigate({
          to: '/usage-logs/$section',
          params: { section: 'common' },
          search: (previous) => ({
            ...previous,
            source: usageSource,
            scope: scope as LogsViewScope,
            page: 1,
            username: undefined,
            channel: undefined,
          }),
        })
      }
    },
    [usageSource, navigate]
  )

  return (
    <>
      <SectionPageLayout>
        <SectionPageLayout.Title>
          {historical ? t('Imported history') : t('Usage Logs')}
        </SectionPageLayout.Title>
        <SectionPageLayout.Actions>
          {(historical ||
            (scopedArchive &&
              !scopedArchive.unmapped &&
              scopedArchive.range !== null)) && (
            <Button
              type='button'
              variant='ghost'
              className='text-muted-foreground max-sm:min-h-11'
              onClick={() => {
                const range = scopedArchive?.range
                const latest =
                  !historical && range ? new Date(range[1] * 1000) : undefined
                void navigate({
                  to: '/usage-logs/$section',
                  params: { section: 'common' },
                  search: (previous) => ({
                    source: historical ? 'native' : 'historical',
                    scope: viewScope,
                    model: previous.model,
                    group: previous.group,
                    username: isAdminView ? previous.username : undefined,
                    token: previous.token,
                    requestId: previous.requestId,
                    pageSize: previous.pageSize,
                    startTime: latest && new Date(latest).setHours(0, 0, 0, 0),
                    endTime:
                      latest && new Date(latest).setHours(23, 59, 59, 999),
                  }),
                })
              }}
            >
              {historical ? t('Native usage') : t('Imported history')}
            </Button>
          )}
          {canManageScope && (
            <Tabs value={viewScope} onValueChange={handleViewScopeChange}>
              <TabsList aria-label={t('Usage scope')}>
                <TabsTrigger value='all'>{t('All')}</TabsTrigger>
                <TabsTrigger value='self'>{t('Only Mine')}</TabsTrigger>
              </TabsList>
            </Tabs>
          )}
        </SectionPageLayout.Actions>
        <SectionPageLayout.Content>
          <UsageLogsTable logCategory='common' />
        </SectionPageLayout.Content>
      </SectionPageLayout>

      <UserInfoDialog
        userId={selectedUserId}
        open={userInfoDialogOpen}
        onOpenChange={setUserInfoDialogOpen}
      />

      <CacheStatsDialog
        open={affinityDialogOpen}
        onOpenChange={setAffinityDialogOpen}
        target={
          affinityTarget
            ? {
                rule_name: affinityTarget.rule_name || '',
                using_group:
                  affinityTarget.using_group ||
                  affinityTarget.selected_group ||
                  '',
                key_hint: affinityTarget.key_hint || '',
                key_fp: affinityTarget.key_fp || '',
              }
            : null
        }
      />
    </>
  )
}

export function UsageLogs() {
  const search = route.useSearch()
  const selectedType = search.type?.[0]
  const historicalType =
    selectedType !== undefined &&
    !NATIVE_LOG_TYPE_FILTERS.some(({ value }) => value === selectedType)
  const auth = useAuthStore((state) => state.auth)
  const accountKey = [auth.user?.id, auth.session?.sid, auth.user?.role].join(
    ':'
  )
  return (
    <UsageLogsProvider
      key={accountKey}
      source={historicalType ? 'historical' : search.source}
      scope={search.scope}
    >
      <UsageLogsContent />
    </UsageLogsProvider>
  )
}
