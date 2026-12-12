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
import { useQuery } from '@tanstack/react-query'
import { getRouteApi } from '@tanstack/react-router'
import { KeyRound, Plus, SearchX, X } from 'lucide-react'
import { type ReactNode, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'

import {
  DISABLED_ROW_DESKTOP,
  DISABLED_ROW_MOBILE,
  DataTablePage,
  useDebouncedColumnFilter,
  useDataTable,
} from '@/components/data-table'
import { ErrorState } from '@/components/error-state'
import { StatusBadge } from '@/components/status-badge'
import { Button } from '@/components/ui/button'
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from '@/components/ui/empty'
import { Input } from '@/components/ui/input'
import { Progress } from '@/components/ui/progress'
import { Skeleton } from '@/components/ui/skeleton'
import { useTableUrlState } from '@/hooks/use-table-url-state'
import { toIntlLocale } from '@/i18n/languages'
import { formatQuota } from '@/lib/format'
import { getServerErrorMessage } from '@/lib/server-error-message'
import type { Table as TanstackTable } from '@/lib/table'
import { cn } from '@/lib/utils'

import { getApiKeys, searchApiKeys } from '../api'
import {
  API_KEY_STATUS,
  API_KEY_STATUS_OPTIONS,
  API_KEY_STATUSES,
  ERROR_MESSAGES,
} from '../constants'
import { isAssistantRuntimeKey } from '../lib'
import { getQuotaProgressColor, getQuotaUsage } from '../lib/quota-usage'
import type { ApiKey, ApiKeyCreationMode } from '../types'
import { ApiKeyCreationSourceBadge } from './api-key-creation-source'
import { ApiKeyTimestampCell } from './api-key-timestamp-cell'
import {
  ApiKeyCell,
  ApiKeyUsedQuota,
  UnlimitedQuotaBadge,
} from './api-keys-cells'
import { useApiKeysColumns } from './api-keys-columns'
import { useApiKeys } from './api-keys-provider'
import { DataTableBulkActions } from './data-table-bulk-actions'
import { DataTableRowActions } from './data-table-row-actions'

const route = getRouteApi('/_authenticated/keys/')
const API_KEYS_COLUMN_VISIBILITY_STORAGE_KEY = 'api-keys:column-visibility'
const API_KEYS_MOBILE_SKELETON_IDS = Array.from(
  { length: 5 },
  (_, index) => `api-key-mobile-skeleton-${index + 1}`
)

function isDisabledApiKeyRow(apiKey: ApiKey) {
  return apiKey.status !== API_KEY_STATUS.ENABLED
}

function ApiKeysMobileSkeleton() {
  return (
    <div className='space-y-3'>
      {API_KEYS_MOBILE_SKELETON_IDS.map((id) => (
        <div key={id} className='bg-card space-y-4 rounded-xl p-4'>
          <div className='flex items-center justify-between'>
            <Skeleton className='h-4 w-32' />
            <Skeleton className='h-5 w-16 rounded-md' />
          </div>
          <div className='flex items-center justify-between gap-3'>
            <Skeleton className='h-7 w-44' />
            <Skeleton className='h-8 w-16' />
          </div>
          <Skeleton className='h-3 w-28' />
        </div>
      ))}
    </div>
  )
}

function ApiKeysMobileList({
  table,
  isLoading,
  creationMode,
  now,
  empty,
}: {
  table: TanstackTable<ApiKey>
  isLoading: boolean
  creationMode: ApiKeyCreationMode
  now: number
  empty: {
    title: string
    description: string
    icon: ReactNode
    action: ReactNode
  }
}) {
  const { t, i18n } = useTranslation()
  const locale = toIntlLocale(i18n.resolvedLanguage || i18n.language)
  const rows = table.getRowModel().rows

  if (isLoading) return <ApiKeysMobileSkeleton />

  if (!rows.length) {
    return (
      <Empty className='gap-4 px-3 py-9'>
        <EmptyHeader className='gap-2'>
          <EmptyMedia variant='icon' className='mb-1'>
            {empty.icon}
          </EmptyMedia>
          <EmptyTitle>{empty.title}</EmptyTitle>
          <EmptyDescription>{empty.description}</EmptyDescription>
        </EmptyHeader>
        {empty.action}
      </Empty>
    )
  }

  return (
    <div className='space-y-3'>
      {rows.map((row) => {
        const apiKey = row.original
        const statusConfig = API_KEY_STATUSES[apiKey.status]
        const { total, remainingPercent } = getQuotaUsage(apiKey)

        return (
          <div
            key={row.id}
            className={cn(
              'bg-card text-card-foreground min-w-0 space-y-3 rounded-xl p-4 wrap-anywhere',
              isDisabledApiKeyRow(apiKey) && DISABLED_ROW_MOBILE
            )}
          >
            <div className='flex min-w-0 items-center gap-2'>
              <div className='flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1'>
                <h3 className='min-w-0 text-base leading-snug font-semibold wrap-anywhere'>
                  {apiKey.name}
                </h3>
                {statusConfig && (
                  <StatusBadge
                    label={t(statusConfig.label)}
                    variant={statusConfig.variant}
                    copyable={false}
                  />
                )}
              </div>
              {isAssistantRuntimeKey(apiKey) ? null : (
                <div className='-me-2 shrink-0 [&_button]:min-h-11 [&_button]:min-w-11'>
                  <DataTableRowActions apiKey={apiKey} />
                </div>
              )}
            </div>

            <ApiKeyCell apiKey={apiKey} />

            <div className='space-y-1.5 pt-1 text-[13px]'>
              <div className='flex items-center justify-between gap-2'>
                <span className='text-muted-foreground'>{t('Quota')}</span>
                {isAssistantRuntimeKey(apiKey) ? (
                  <span className='text-muted-foreground text-right'>
                    {t('Billed to super administrator wallet')}
                  </span>
                ) : apiKey.unlimited_quota ? (
                  <UnlimitedQuotaBadge apiKey={apiKey} />
                ) : (
                  <span className='text-end font-medium tabular-nums'>
                    {formatQuota(apiKey.remain_quota)}
                    <span className='text-muted-foreground font-normal'>
                      {' / '}
                      {total === null ? t('Unavailable') : formatQuota(total)}
                    </span>
                  </span>
                )}
              </div>
              {isAssistantRuntimeKey(apiKey) ||
              apiKey.unlimited_quota ||
              total === null ||
              remainingPercent === null ||
              total <= 0 ? null : (
                <Progress
                  value={remainingPercent}
                  aria-label={t('Remaining quota')}
                  className={cn(
                    'h-1.5',
                    getQuotaProgressColor(remainingPercent)
                  )}
                />
              )}
              <div className='flex items-center justify-between gap-2'>
                <span className='text-muted-foreground'>{t('Used quota')}</span>
                {isAssistantRuntimeKey(apiKey) ? (
                  <span className='text-muted-foreground text-right'>
                    {t('Tracked in assistant funding')}
                  </span>
                ) : (
                  <ApiKeyUsedQuota apiKey={apiKey} />
                )}
              </div>
              {apiKey.group && !isAssistantRuntimeKey(apiKey) && (
                <div className='flex items-center justify-between gap-2'>
                  <span className='text-muted-foreground'>{t('Group')}</span>
                  <span className='min-w-0 text-end font-medium'>
                    {apiKey.group}
                  </span>
                </div>
              )}
              {apiKey.accessed_time > 0 && (
                <div className='flex items-center justify-between gap-2'>
                  <span className='text-muted-foreground'>
                    {t('Last Used')}
                  </span>
                  <ApiKeyTimestampCell
                    timestamp={apiKey.accessed_time}
                    now={now}
                    locale={locale}
                    justNowLabel={t('Just now')}
                    className='min-w-0'
                  />
                </div>
              )}
              {creationMode === 'automatic' ? (
                <div className='flex items-center justify-between gap-2 text-xs'>
                  <span className='text-muted-foreground'>
                    {t('Creation source')}
                  </span>
                  <ApiKeyCreationSourceBadge apiKey={apiKey} />
                </div>
              ) : null}
            </div>
          </div>
        )
      })}
    </div>
  )
}

export function ApiKeysTable({
  creationMode,
}: {
  creationMode: ApiKeyCreationMode
}) {
  const { t } = useTranslation()
  const { refreshTrigger, setOpen } = useApiKeys()
  const [now, setNow] = useState(() => Date.now())
  const columns = useApiKeysColumns(now, creationMode)

  useEffect(() => {
    const intervalId = window.setInterval(() => {
      setNow(Date.now())
    }, 30_000)

    return () => window.clearInterval(intervalId)
  }, [])

  const {
    globalFilter,
    onGlobalFilterChange,
    columnFilters,
    onColumnFiltersChange,
    pagination,
    onPaginationChange,
    ensurePageInRange,
  } = useTableUrlState({
    search: route.useSearch(),
    navigate: route.useNavigate(),
    pagination: { defaultPage: 1, defaultPageSize: 20 },
    globalFilter: { enabled: true, key: 'filter' },
    columnFilters: [
      { columnId: 'status', searchKey: 'status', type: 'array' },
      { columnId: '_tokenSearch', searchKey: 'token', type: 'string' },
    ],
  })

  const {
    value: tokenFilter,
    inputValue: tokenFilterInput,
    onChange: onTokenChange,
    onCompositionStart,
    onCompositionEnd,
    resetInput: resetTokenInput,
  } = useDebouncedColumnFilter({
    columnFilters,
    columnId: '_tokenSearch',
    onColumnFiltersChange,
  })
  const shouldSearch = Boolean(globalFilter?.trim() || tokenFilter.trim())

  // Fetch data with React Query
  // eslint-disable-next-line @tanstack/query/exhaustive-deps
  const { data, isLoading, isFetching, isError, error, refetch } = useQuery({
    queryKey: [
      'keys',
      pagination.pageIndex + 1,
      pagination.pageSize,
      globalFilter,
      tokenFilter,
      refreshTrigger,
      creationMode,
    ],
    queryFn: async () => {
      const result = shouldSearch
        ? await searchApiKeys({
            keyword: globalFilter,
            token: tokenFilter,
            p: pagination.pageIndex + 1,
            size: pagination.pageSize,
            creation_mode: creationMode,
          })
        : await getApiKeys({
            p: pagination.pageIndex + 1,
            size: pagination.pageSize,
            creation_mode: creationMode,
          })

      if (!result.success) {
        throw new Error(
          result.message ||
            t(
              shouldSearch
                ? ERROR_MESSAGES.SEARCH_FAILED
                : ERROR_MESSAGES.LOAD_FAILED
            )
        )
      }

      return {
        items: result.data?.items || [],
        total: result.data?.total || 0,
        creationMode,
      }
    },
    retry: false,
    placeholderData: (previousData) =>
      previousData?.creationMode === creationMode ? previousData : undefined,
  })

  const apiKeys = data?.items || []

  const { table } = useDataTable({
    data: apiKeys,
    columns,
    enableRowSelection: (row) => !isAssistantRuntimeKey(row.original),
    columnFilters,
    columnVisibilityStorageKey: API_KEYS_COLUMN_VISIBILITY_STORAGE_KEY,
    globalFilter,
    pagination,
    globalFilterFn: () => true,
    onPaginationChange,
    onGlobalFilterChange,
    onColumnFiltersChange,
    manualPagination: true,
    totalCount: data?.total || 0,
    ensurePageInRange,
  })

  // An empty list is only a "you have nothing yet" state when no filter is
  // narrowing it; otherwise the right next step is to clear the filter.
  const hasFilters =
    shouldSearch ||
    columnFilters.some(({ value }) =>
      Array.isArray(value) ? value.length > 0 : Boolean(value)
    )
  const showCreateCta = creationMode === 'manual' && !hasFilters
  const clearFilters = () => {
    onGlobalFilterChange?.('')
    onColumnFiltersChange([])
    resetTokenInput()
  }

  if (isError) {
    return (
      <div role='alert'>
        <ErrorState
          title={t(ERROR_MESSAGES.LOAD_FAILED)}
          description={getServerErrorMessage(error) ?? t('Failed to load data')}
          onRetry={() => void refetch()}
        />
      </div>
    )
  }

  const empty = {
    title: hasFilters
      ? t('No results found')
      : creationMode === 'automatic'
        ? t('No automatically created API keys')
        : t('No API Keys Found'),
    description: hasFilters
      ? t('No API keys match the current filters.')
      : creationMode === 'automatic'
        ? t(
            'Keys created for site features appear here. Keys created with the assistant appear after your confirmation.'
          )
        : t('No API keys available. Create your first API key to get started.'),
    icon: hasFilters ? (
      <SearchX aria-hidden='true' />
    ) : (
      <KeyRound aria-hidden='true' />
    ),
    action: hasFilters ? (
      <Button className='min-h-11' variant='outline' onClick={clearFilters}>
        {t('Clear filters')}
      </Button>
    ) : showCreateCta ? (
      <Button className='min-h-11' onClick={() => setOpen('create')}>
        <Plus className='h-4 w-4' />
        {t('Create API Key')}
      </Button>
    ) : undefined,
  }

  return (
    <DataTablePage
      table={table}
      columns={columns}
      isLoading={isLoading}
      isFetching={isFetching}
      emptyTitle={empty.title}
      emptyDescription={empty.description}
      emptyIcon={empty.icon}
      emptyAction={empty.action}
      skeletonKeyPrefix='api-keys-skeleton'
      applyHeaderSize
      fixedHeight={false}
      paginationInFooter={false}
      toolbarProps={{
        searchPlaceholder: t('Filter by name...'),
        searchDebounceMs: 220,
        onReset: resetTokenInput,
        additionalFilterSummary: tokenFilter ? (
          <Button
            type='button'
            size='sm'
            variant='secondary'
            className='min-h-11 max-w-full sm:min-h-9'
            onClick={() => {
              resetTokenInput()
              onColumnFiltersChange((previous) =>
                previous.filter(({ id }) => id !== '_tokenSearch')
              )
            }}
            aria-label={`${t('Clear search')} · ${t('API Key')}`}
          >
            {t('API Key')}
            <X aria-hidden='true' />
          </Button>
        ) : null,
        additionalSearch: (
          <Input
            placeholder={t('Filter by API key...')}
            aria-label={t('Filter by API key...')}
            value={tokenFilterInput}
            onChange={onTokenChange}
            onCompositionStart={onCompositionStart}
            onCompositionEnd={onCompositionEnd}
            autoComplete='off'
            autoCapitalize='none'
            spellCheck={false}
            className='h-11 w-full sm:h-9 sm:w-50 lg:w-60'
          />
        ),
        filters: [
          {
            columnId: 'status',
            title: t('Status'),
            options: API_KEY_STATUS_OPTIONS,
            singleSelect: true,
          },
        ],
      }}
      mobile={
        <ApiKeysMobileList
          table={table}
          isLoading={isLoading}
          creationMode={creationMode}
          now={now}
          empty={empty}
        />
      }
      getRowClassName={(row) =>
        isDisabledApiKeyRow(row.original) ? DISABLED_ROW_DESKTOP : undefined
      }
      bulkActions={<DataTableBulkActions table={table} />}
    />
  )
}
