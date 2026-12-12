/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { ChartNoAxesCombined, X } from 'lucide-react'
import { lazy, Suspense, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { getUserQuotaDates } from '@/features/dashboard/api'
import { toIntlLocale } from '@/i18n/languages'
import { formatHistoricalRawQuota } from '@/lib/historical-quota-money'
import { ROLE } from '@/lib/roles'
import { useAuthStore } from '@/stores/auth-store'

import {
  buildOverviewUsage,
  overviewUsageRange,
  type OverviewMetric,
} from './overview-personalization-data'

const ChartCard = lazy(() =>
  import('@/features/assistant/assistant-visualization').then((module) => ({
    default: module.AssistantVisualizationCard,
  }))
)

export function OverviewUsageCharts() {
  const { t, i18n } = useTranslation()
  const user = useAuthStore((state) => state.auth.user)
  const isAdmin = Boolean(user && user.role >= ROLE.ADMIN)
  const [days, setDays] = useState(7)
  const [scope, setScope] = useState<'all' | 'personal'>('all')
  const allAccounts = isAdmin && scope === 'all'
  const modelSelect = useRef<HTMLSelectElement>(null)
  const [modelFilter, setModelFilter] = useState<{
    owner: number
    allAccounts: boolean
    model: string
  } | null>(null)
  const [metric, setMetric] = useState<OverviewMetric>('requests')
  const query = useQuery({
    queryKey: ['overview-recorded-usage', user?.id, allAccounts, days],
    queryFn: async ({ signal }) => {
      const range = overviewUsageRange(days)
      const data = await getUserQuotaDates(range, allAccounts, signal)
      return {
        rows: data.data,
        coverage: data.coverage,
        availability: data.availability,
        ...range,
      }
    },
    enabled: Boolean(user?.id),
    staleTime: 60_000,
    refetchInterval: 60_000,
    retry: false,
  })
  // Scope the chooser to this response. Never retain an admin-only model
  // in the personal view or carry a model across account switches.
  const models = useMemo(() => {
    const names = new Set<string>()
    if (query.data && !query.isError) {
      const { rows, start_timestamp, end_timestamp } = query.data
      for (const row of rows) {
        if (
          row.model_name &&
          row.created_at >= start_timestamp &&
          row.created_at <= end_timestamp
        ) {
          names.add(row.model_name)
        }
      }
    }
    return [...names].sort()
  }, [query.data, query.isError])
  const model =
    modelFilter &&
    modelFilter.owner === user?.id &&
    modelFilter.allAccounts === allAccounts &&
    models.includes(modelFilter.model)
      ? modelFilter.model
      : ''
  const partialAdminUsage =
    allAccounts &&
    (query.data?.availability === 'partial' ||
      query.data?.coverage?.complete !== true ||
      query.data?.coverage?.historical_imports !== true)
  const provenance = allAccounts
    ? query.data?.coverage?.historical_imports === true
      ? t('All accounts: current usage and imported history')
      : t('All accounts: native Core usage')
    : query.data?.coverage?.historical_imports === true
      ? t('Your account: current usage and imported history')
      : t('Recorded account usage')
  const usage = useMemo(() => {
    if (!query.data) return undefined
    try {
      return buildOverviewUsage(
        model
          ? query.data.rows.filter((row) => row.model_name === model)
          : query.data.rows,
        metric,
        query.data.start_timestamp,
        query.data.end_timestamp,
        i18n.language,
        t('Other models'),
        t('Unknown model'),
        { includeUnreportedDays: !partialAdminUsage }
      )
    } catch {
      return undefined
    }
  }, [query.data, metric, model, i18n.language, t, partialAdminUsage])
  const metricLabels: Record<OverviewMetric, string> = {
    requests: t('Requests'),
    tokens: t('Tokens'),
    quota: t('Raw credits'),
  }
  const name = metricLabels[metric]
  const formatChartValue =
    metric === 'quota'
      ? (value: number) =>
          formatHistoricalRawQuota(
            value,
            '',
            toIntlLocale(i18n.language)
          ).trimEnd()
      : undefined
  const loading = query.isPending
  const failed = query.isError || (query.isSuccess && !usage)
  const empty = query.isSuccess && !failed && query.data.rows.length === 0
  const tokensUnavailable =
    metric === 'tokens' && !empty && usage?.hasTextTokenData === false
  return (
    <section
      className='overview-usage-charts'
      aria-label={provenance}
      aria-busy={query.isFetching}
    >
      <header className='overview-chart-toolbar'>
        <div>
          <h2 className='text-xl font-semibold tracking-tight'>
            {t('Usage statistics')}
          </h2>
          <p className='overview-chart-caption'>
            {allAccounts ? provenance : t('Your account only')}
            {query.isRefetching && (
              <span className='overview-chart-refresh'>
                <span className='sr-only'>{t('Loading')}</span>
              </span>
            )}
          </p>
        </div>
        <div className='overview-chart-controls'>
          {isAdmin && (
            <select
              className='overview-chart-select'
              aria-label={t('Usage scope')}
              value={scope}
              onChange={(event) => {
                setModelFilter(null)
                setScope(event.target.value as 'all' | 'personal')
              }}
            >
              <option value='all'>{t('All accounts')}</option>
              <option value='personal'>{t('My account')}</option>
            </select>
          )}
          <select
            className='overview-chart-select'
            aria-label={t('Time range')}
            value={days}
            onChange={(event) => {
              setModelFilter(null)
              setDays(Number(event.target.value))
            }}
          >
            <option value={7}>{t('Last 7 days')}</option>
            <option value={30}>{t('Last 30 days')}</option>
          </select>
          {loading && user && (
            <div className='overview-model-control' aria-hidden='true'>
              <Skeleton className='h-11 w-full' />
            </div>
          )}
          {models.length > 0 && user && (
            <div className='overview-model-control'>
              <select
                ref={modelSelect}
                className='overview-chart-select overview-model-select'
                aria-label={t('Model')}
                value={model}
                title={model || t('All models')}
                onChange={(event) =>
                  setModelFilter({
                    owner: user.id,
                    allAccounts,
                    model: event.target.value,
                  })
                }
              >
                <option value=''>{t('All models')}</option>
                {models.map((name) => (
                  <option key={name} value={name}>
                    {name}
                  </option>
                ))}
              </select>
              {model && (
                <Button
                  type='button'
                  variant='ghost'
                  size='icon-lg'
                  aria-label={t('Clear selection')}
                  title={t('All models')}
                  onClick={() => {
                    setModelFilter(null)
                    modelSelect.current?.focus()
                  }}
                >
                  <X aria-hidden='true' />
                </Button>
              )}
            </div>
          )}
          <div
            className='overview-chart-metrics'
            role='group'
            aria-label={t('Usage metric')}
          >
            {(['requests', 'tokens', 'quota'] as const).map((value) => (
              <Button
                type='button'
                key={value}
                size='sm'
                variant='ghost'
                aria-pressed={metric === value}
                onClick={() => setMetric(value)}
              >
                {metricLabels[value]}
              </Button>
            ))}
          </div>
        </div>
      </header>
      {!loading && !failed && partialAdminUsage && (
        <p className='overview-chart-coverage' role='status'>
          {t(
            'All accounts shows native requests. Imported history is available in Usage logs or My account.'
          )}
        </p>
      )}
      {loading && (
        <div
          className='overview-chart-grid'
          role='status'
          aria-label={t('Loading')}
          aria-busy='true'
        >
          <Skeleton className='h-80 rounded-2xl' />
          <Skeleton className='h-80 rounded-2xl' />
        </div>
      )}
      {failed && (
        <div className='overview-chart-empty' role='alert'>
          <p>
            {t(
              'Usage could not be loaded. No zero values have been substituted.'
            )}
          </p>
          <Button
            type='button'
            variant='outline'
            disabled={query.isFetching}
            onClick={() => void query.refetch()}
          >
            {t('Retry')}
          </Button>
        </div>
      )}
      {empty && (
        <div className='overview-chart-empty' role='status'>
          <ChartNoAxesCombined
            className='text-muted-foreground size-7'
            aria-hidden='true'
          />
          <h3 className='font-medium'>
            {partialAdminUsage
              ? t('No native requests in this period')
              : t('No recorded usage in this period')}
          </h3>
          <p className='text-muted-foreground max-w-xl text-sm'>
            {partialAdminUsage
              ? t(
                  'Imported logs are preserved separately and are not included in this chart.'
                )
              : t('Your charts will appear after usage is recorded.')}
          </p>
          {partialAdminUsage && (
            <Button variant='outline' render={<a href='/usage-logs/common' />}>
              {t('Usage Logs')}
            </Button>
          )}
        </div>
      )}
      {!loading && !failed && tokensUnavailable && (
        <div className='overview-chart-empty' role='status'>
          {t('Unavailable')}
        </div>
      )}
      {!loading && !failed && !empty && !tokensUnavailable && usage && (
        <Suspense fallback={<Skeleton className='h-80 rounded-2xl' />}>
          <div className='overview-chart-grid' data-filtered={Boolean(model)}>
            <ChartCard
              provenance={provenance}
              formatChartValue={formatChartValue}
              visual={{
                kind: 'chart',
                title: model
                  ? `${t('Daily usage trend')} · ${model}`
                  : t('Daily usage trend'),
                chart_type: 'line',
                labels: usage.labels,
                series: [{ name, values: usage.values }],
                unit: metric === 'quota' ? name : '',
                source: t('Local dates · {{days}} days', { days }),
              }}
            />
            {!model && (
              <ChartCard
                provenance={provenance}
                formatChartValue={formatChartValue}
                visual={{
                  kind: 'chart',
                  title: t('Model distribution'),
                  chart_type: 'donut',
                  labels: usage.models.map((row) => row[0]),
                  series: [{ name, values: usage.models.map((row) => row[1]) }],
                  unit: name,
                  source: t('Top five models; the remainder is combined.'),
                }}
              />
            )}
          </div>
        </Suspense>
      )}
      {metric === 'quota' && (
        <p className='text-muted-foreground mt-3 text-xs'>
          {t('Historical monetary value unavailable')}
        </p>
      )}
      {metric === 'tokens' &&
        usage?.tokenCountScope === 'settled_text_requests' && (
          <p className='text-muted-foreground mt-3 text-xs'>
            {t('Tokens cover settled text requests only.')}
          </p>
        )}
      {typeof usage?.outputImageCount === 'number' &&
        usage.outputImageCount > 0 && (
          <p className='text-muted-foreground mt-3 text-xs'>
            {t('Images (billing quantity)')}: {usage.outputImageCount}
          </p>
        )}
      <p className='text-muted-foreground mt-3 text-xs'>
        {!allAccounts && <span>{provenance}. </span>}
        {t(
          'Recorded usage may appear with a delay. Dates follow your browser time zone.'
        )}
      </p>
    </section>
  )
}
