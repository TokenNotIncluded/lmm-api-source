/*
Copyright (C) 2026 LIghtJUNction
SPDX-License-Identifier: AGPL-3.0-or-later
*/
import { ChevronRight } from 'lucide-react'

import { Badge } from '@/components/ui/badge'

import type { MarketSummary } from './api'
import { useMarketTranslation as useTranslation } from './provider-i18n'

type TFn = ReturnType<typeof useTranslation>['t']

function executionBadge(type: string) {
  if (type === 'remote') return 'Remote MCP'
  return 'Serverless MCP'
}

function priceLabel(
  item: MarketSummary,
  formatQuota: (quota: number) => string,
  t: TFn
) {
  if ((item.provider_tools ?? 0) > 0) {
    return t('Live upstream price × multiplier; capped per call')
  }
  if ((item.metered_tools ?? 0) > 0) return t('Usage-based billing')
  if (item.max_price_quota === 0) return t('Free tool')
  const min = item.min_price_quota as number
  const max = item.max_price_quota as number
  return t('{{amount}} per successful call', {
    amount:
      min === max
        ? formatQuota(min)
        : `${formatQuota(min)} – ${formatQuota(max)}`,
  })
}

export function MarketCatalogGrid({
  items,
  formatQuota,
  onSelect,
}: {
  items: MarketSummary[]
  formatQuota: (quota: number) => string
  onSelect: (id: string) => void
}) {
  const { t } = useTranslation()
  return (
    <div className='grid gap-4 sm:grid-cols-2 xl:grid-cols-3'>
      {items.map((item) => (
        <button
          type='button'
          key={item.id}
          className='hover:bg-muted/40 focus-visible:ring-ring group flex min-h-52 w-full min-w-0 flex-col gap-6 rounded-xl border p-5 text-left transition-colors outline-none focus-visible:ring-2 focus-visible:ring-offset-2'
          onClick={() => onSelect(item.id)}
        >
          <span className='min-w-0'>
            <strong className='block text-base font-semibold break-words group-hover:underline group-hover:underline-offset-4'>
              {item.name}
            </strong>
            <span className='text-muted-foreground mt-1.5 line-clamp-2 block max-w-[70ch] text-sm leading-6 break-words'>
              {item.description}
            </span>
            <span className='text-muted-foreground mt-2 block text-xs'>
              {item.execution_type === 'builtin'
                ? t('Platform builtin')
                : t('Provider account {{id}}', { id: item.owner_id })}
            </span>
          </span>
          <span className='mt-auto flex w-full min-w-0 items-center justify-between gap-3'>
            <span className='flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1.5'>
              <Badge variant='outline' className='max-w-full whitespace-normal'>
                {item.execution_type === 'builtin'
                  ? t('Free tool calls')
                  : executionBadge(item.execution_type)}
              </Badge>
              {item.tool_count !== undefined && (
                <span className='text-muted-foreground text-xs tabular-nums'>
                  {t('{{count}} tools', { count: item.tool_count })}
                </span>
              )}
              {item.execution_type !== 'builtin' &&
                item.min_price_quota !== undefined &&
                item.max_price_quota !== undefined && (
                  <span className='basis-full text-sm font-medium break-words tabular-nums'>
                    {priceLabel(item, formatQuota, t)}
                  </span>
                )}
            </span>
            <ChevronRight
              aria-hidden='true'
              className='text-muted-foreground size-4 shrink-0 transition-transform group-hover:translate-x-0.5 motion-reduce:transition-none'
            />
          </span>
        </button>
      ))}
    </div>
  )
}
