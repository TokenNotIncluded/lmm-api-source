/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { cn } from '@/lib/utils'

import type {
  NativeChannelSort,
  NativeChannelSortInput,
  NativeChannelStatistics,
  NativeChannelSummary,
} from '../native-channel-statistics'

export function NativeChannelSortFields({
  value,
  onChange,
  units,
  disabled,
}: {
  disabled: boolean
  units: string[]
  value: NativeChannelSortInput
  onChange: (value: NativeChannelSortInput) => void
}) {
  const { t } = useTranslation()
  const id = useId()
  return (
    <div className='grid min-w-0 gap-3 @min-[40rem]/routing:grid-cols-3'>
      <label htmlFor={`${id}-sort`} className='min-w-0 space-y-1 text-sm'>
        <span>{t('Sort by')}</span>
        <select
          disabled={disabled}
          id={`${id}-sort`}
          value={value.sort}
          className='border-input bg-background block h-11 w-full min-w-0 rounded-md border px-3'
          onChange={(e) =>
            onChange({
              ...value,
              sort: e.target.value as NativeChannelSort,
              page: 1,
            })
          }
        >
          {(
            [
              ['id', 'ID'],
              ['name', 'Name'],
              ['priority', 'Priority'],
              ['lifetime', 'channelCounters.lifetime'],
              ['balance', 'Balance'],
              ['response_time', 'channelSorting.catalogDuration'],
              ['test_time', 'channelSorting.catalogTime'],
            ] as const
          ).map(([key, label]) => (
            <option key={key} value={key}>
              {t(label)}
            </option>
          ))}
        </select>
      </label>
      <label htmlFor={`${id}-order`} className='min-w-0 space-y-1 text-sm'>
        <span>{t('Sort order')}</span>
        <select
          disabled={disabled}
          id={`${id}-order`}
          value={value.order}
          className='border-input bg-background block h-11 w-full min-w-0 rounded-md border px-3'
          onChange={(e) =>
            onChange({
              ...value,
              order: e.target.value as 'asc' | 'desc',
              page: 1,
            })
          }
        >
          <option value='asc'>{t('Ascending')}</option>
          <option value='desc'>{t('Descending')}</option>
        </select>
      </label>
      {value.sort === 'balance' && (
        <label htmlFor={`${id}-unit`} className='min-w-0 space-y-1 text-sm'>
          <span>{t('channelSorting.balanceUnit')}</span>
          <select
            disabled={disabled}
            id={`${id}-unit`}
            value={value.unit}
            className='border-input bg-background block h-11 w-full min-w-0 rounded-md border px-3'
            onChange={(e) =>
              onChange({ ...value, unit: e.target.value, page: 1 })
            }
          >
            <option value=''>{t('channelSorting.balanceUnit')}</option>
            {[...new Set([...units, ...(value.unit ? [value.unit] : [])])].map(
              (unit) => (
                <option key={unit} value={unit}>
                  {unit}
                </option>
              )
            )}
          </select>
        </label>
      )}
    </div>
  )
}

export function NativeChannelOperationsSummary({
  value,
}: {
  value: NativeChannelSummary
}) {
  const { t } = useTranslation()
  const metrics = [
    { label: t('Total'), value: value.total },
    { label: t('Enabled'), value: value.enabled },
    { label: t('Success'), value: value.successful },
    { label: t('Failed'), value: value.failed, alert: value.failed > 0 },
    { label: t('Untested'), value: value.untested },
    { label: t('Slow (> 5s)'), value: value.slow_over_5000ms },
    { label: t('Zero balances'), value: value.zero_balance },
    { label: t('Unknown balances'), value: value.unknown_balance },
    {
      label: t('Average duration'),
      value:
        value.average_response_time_ms === null
          ? t('Unknown')
          : `${value.average_response_time_ms} ms`,
    },
  ]
  return (
    <section className='bg-card rounded-lg px-4 py-3' aria-label={t('Summary')}>
      <h3 className='sr-only'>{t('Summary')}</h3>
      <dl className='grid grid-cols-3 items-start gap-x-3 gap-y-4 [overflow-wrap:anywhere] @min-[60rem]/routing:grid-cols-9'>
        {metrics.map((metric, index) => (
          <div key={metric.label} className='flex min-w-0 flex-col gap-1'>
            <dt className='text-muted-foreground text-xs'>{metric.label}</dt>
            <dd
              className={cn(
                'order-first leading-6 tabular-nums',
                index < 4 ? 'text-xl font-semibold' : 'text-sm font-medium',
                metric.alert && 'text-destructive'
              )}
            >
              {metric.value}
            </dd>
          </div>
        ))}
      </dl>
      {value.total > 0 && (
        <div aria-hidden='true' className='native-catalog-breakdown'>
          <span style={{ flexGrow: value.successful }} className='bg-success' />
          <span style={{ flexGrow: value.failed }} className='bg-destructive' />
          <span
            style={{ flexGrow: value.untested }}
            className='bg-muted-foreground/30'
          />
        </div>
      )}
    </section>
  )
}

export function NativeChannelStatisticsSummary({
  value,
  diagnostics = false,
}: {
  diagnostics?: boolean
  value: NativeChannelStatistics | undefined
}) {
  const { t } = useTranslation()
  if (!value) return null
  const balance = value.observation
  if (diagnostics && !value.routing_health) return null
  const metrics: {
    label: string
    value: string
    title?: string
    tone?: string
  }[] = diagnostics
    ? []
    : [
        {
          label: t('channelCounters.lifetime'),
          value: value.lifetime.complete
            ? `${value.lifetime.total_usd} USD`
            : t('Unknown'),
        },
        {
          label: t('Balance'),
          value:
            balance?.balance === null || balance?.balance === undefined
              ? t('Unknown')
              : `${balance.balance} ${balance.unit_label ?? t('channelBalance.unitUnknown')}`,
          title: balance?.balance == null ? t('Unavailable') : undefined,
        },
        {
          label: t('channelSorting.catalogDuration'),
          value:
            value.response_time === null
              ? t('Unknown')
              : `${value.response_time} ms`,
        },
      ]
  const health = value.routing_health
  if (health) {
    const states = {
      healthy: t('Healthy'),
      manually_disabled: t('Manually disabled'),
      auto_disabled: t('Automatically disabled'),
      degraded: t('Degraded'),
    }
    const reasons = {
      http_status: `HTTP ${health.status_code ?? '—'}`,
      error_keyword: t('Failure keywords'),
      slow_response: t('Slow response'),
      probe_failure: t('Probe failed'),
    }
    const time = (seconds: number | null) =>
      seconds === null ? '—' : new Date(seconds * 1000).toLocaleString()
    if (!diagnostics) {
      metrics.push({
        label: t('Health'),
        value: states[health.state],
        tone: {
          healthy: 'text-success',
          manually_disabled: 'text-muted-foreground',
          auto_disabled: 'text-destructive',
          degraded: 'text-warning',
        }[health.state],
      })
    } else {
      metrics.push(
        {
          label: t('Scope'),
          value: health.disabled_scope
            ? {
                manual: t('Manual'),
                channel: t('Channel'),
                credential: t('API Key'),
              }[health.disabled_scope]
            : '—',
        },
        {
          label: t('Available keys'),
          value: String(health.available_key_count),
        },
        {
          label: t('Disabled Reason'),
          value: health.reason ? reasons[health.reason] : '—',
        },
        { label: t('Last probe'), value: time(health.last_probe_at) },
        {
          label: t('Latency'),
          value: health.latency_ms === null ? '—' : `${health.latency_ms} ms`,
        },
        { label: t('Next recovery check'), value: time(health.next_probe_at) }
      )
    }
  }
  return (
    <dl
      className={
        diagnostics ? 'native-channel-diagnostics' : 'native-channel-summary'
      }
    >
      {metrics.map((metric) => (
        <div key={metric.label} className='min-w-0 space-y-1'>
          <dt className='text-muted-foreground text-xs'>{metric.label}</dt>
          <dd
            className={cn('font-medium tabular-nums', metric.tone)}
            title={metric.title}
          >
            {metric.value}
          </dd>
        </div>
      ))}
    </dl>
  )
}

export function NativeChannelStatisticsRow({
  value,
}: {
  value: NativeChannelStatistics | undefined
}) {
  const { t } = useTranslation()
  if (!value) return null
  const balance = value.observation
  const probe = value.catalog_observation
  return (
    <div className='space-y-1 text-sm'>
      {balance && (
        <p>
          {t('channelBalance.source')}:{' '}
          {t(
            `channelBalance.${balance.kind === 'provider' ? 'provider' : balance.kind === 'copied' ? 'copied' : balance.kind === 'reset' ? 'reset' : 'unknown'}`
          )}{' '}
          · {t('channelSorting.balanceObservedAt')}:{' '}
          {balance.balance_updated_time === null
            ? t('Unknown')
            : new Date(balance.balance_updated_time * 1000).toLocaleString()}
        </p>
      )}
      <p>
        {t('channelSorting.catalogTime')}:{' '}
        {probe
          ? new Date(probe.observed_at * 1000).toLocaleString()
          : t('Unknown')}{' '}
        {probe && `· ${t(probe.result === 'success' ? 'Success' : 'Failed')}`}
      </p>
      <p className='text-muted-foreground text-xs'>
        {t('channelSorting.catalogNote')}
      </p>
    </div>
  )
}
