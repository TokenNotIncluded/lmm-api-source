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
import { useTranslation } from 'react-i18next'

import { BadgeCell, BadgeListCell } from '@/components/data-table'
import { GroupBadge } from '@/components/group-badge'
import { StatusBadge } from '@/components/status-badge'
import { getLobeIcon } from '@/lib/lobe-icon'
import type { ColumnDef } from '@/lib/table'

import { DEFAULT_TOKEN_UNIT, getEndpointTypeLabel } from '../constants'
import {
  getDynamicDisplayGroupRatio,
  getDynamicPricingSummary,
} from '../lib/dynamic-price'
import { parseTags } from '../lib/filters'
import { isTokenBasedModel } from '../lib/model-helpers'
import { getModelPerfDisplay, type ModelPerfBadgeData } from '../lib/model-perf'
import {
  formatPrice,
  hasCacheReadPrice,
  formatRequestPrice,
  stripTrailingZeros,
} from '../lib/price'
import { getUpstreamCostPrice } from '../lib/upstream-cost'
import type { PricingModel, TokenUnit, PriceDisplayCurrency } from '../types'
import { ModelBillingModeBadge } from './model-billing-mode-badge'
import { ModelPerfStatus } from './model-perf-badge'
import { ModelRuntimeBadge } from './model-runtime-badge'
import { UpstreamCostPricing } from './upstream-cost-pricing'

// ----------------------------------------------------------------------------
// Pricing Table Columns
// ----------------------------------------------------------------------------

export interface PricingColumnsOptions {
  tokenUnit?: TokenUnit
  displayCurrency?: PriceDisplayCurrency
  selectedGroup?: string
  onModelClick?: (modelName: string) => void
  /** Per-model performance summary; absent entries render the empty state. */
  perfMap?: ReadonlyMap<string, ModelPerfBadgeData>
}

export function usePricingColumns(
  options: PricingColumnsOptions = {}
): ColumnDef<PricingModel>[] {
  const { t } = useTranslation()
  const {
    tokenUnit = DEFAULT_TOKEN_UNIT,
    displayCurrency = 'USD',
    selectedGroup,
    perfMap,
  } = options

  const tokenUnitLabel = tokenUnit === 'K' ? '1K' : '1M'

  const getPerf = (modelName: string) => perfMap?.get(modelName)

  return [
    // Model column
    {
      accessorKey: 'model_name',
      header: t('Model'),
      cell: ({ row }) => {
        const model = row.original
        const modelIconKey = model.icon || model.vendor_icon
        const modelIcon = modelIconKey ? getLobeIcon(modelIconKey, 14) : null

        const name = (
          <span className='min-w-0 font-mono text-sm font-medium wrap-anywhere whitespace-normal'>
            {model.model_name}
          </span>
        )

        return (
          <div className='flex max-w-full min-w-0 items-center gap-2'>
            {modelIcon}
            {options.onModelClick ? (
              <button
                type='button'
                aria-haspopup='dialog'
                className='hover:text-primary focus-visible:ring-ring min-h-11 min-w-0 rounded-sm text-start focus-visible:ring-2 focus-visible:outline-none'
                onClick={(event) => {
                  event.stopPropagation()
                  options.onModelClick?.(model.model_name)
                }}
              >
                {name}
              </button>
            ) : (
              name
            )}
          </div>
        )
      },
      minSize: 200,
    },

    // Type column
    {
      accessorKey: 'quota_type',
      header: t('Type'),
      cell: ({ row }) => (
        <ModelBillingModeBadge
          model={row.original}
          selectedGroup={selectedGroup}
          className='-ml-1.5'
        />
      ),
      size: 110,
      enableSorting: false,
    },

    // Price column
    {
      accessorKey: 'price',
      header: t('Price'),
      cell: ({ row }) => {
        const model = row.original
        const dynamicSummary = getDynamicPricingSummary(model, {
          tokenUnit,
          displayCurrency,
          groupRatioMultiplier: getDynamicDisplayGroupRatio(
            model,
            selectedGroup
          ),
        })

        if (getUpstreamCostPrice(model, selectedGroup)) {
          return (
            <UpstreamCostPricing model={model} selectedGroup={selectedGroup} />
          )
        }
        if (model.quota_type === 2) {
          return (
            <span className='text-muted-foreground text-xs'>
              {t('Image prices')}
            </span>
          )
        }

        if (dynamicSummary) {
          if (dynamicSummary.isSpecialExpression) {
            return (
              <div className='max-w-full min-w-0'>
                <div className='forge-price-warning-text text-xs font-medium'>
                  {t('Special billing expression')}
                </div>
                <div className='text-muted-foreground text-[11px]'>
                  {t('Unable to parse structured pricing')}
                </div>
                <code className='text-muted-foreground/70 mt-1 line-clamp-2 block font-mono text-[10px] leading-relaxed break-all'>
                  {dynamicSummary.rawExpression}
                </code>
              </div>
            )
          }

          const primaryEntries = dynamicSummary.primaryEntries.slice(0, 3)
          const hasDurationPrice = primaryEntries.some(
            (entry) => entry.unit === 'minute'
          )
          if (primaryEntries.length === 0) {
            return (
              <span className='text-muted-foreground text-xs'>
                {t('Tiered pricing')}
              </span>
            )
          }

          return (
            <div className='max-w-full min-w-0'>
              <span className='font-mono text-sm tabular-nums'>
                {primaryEntries.map((entry, index) => (
                  <span key={entry.key}>
                    {index > 0 && (
                      <span className='text-muted-foreground/40 mx-1'>/</span>
                    )}
                    {stripTrailingZeros(entry.formatted)}
                    {hasDurationPrice && (
                      <span className='text-muted-foreground ml-1 text-xs'>
                        /{' '}
                        {entry.unit === 'minute'
                          ? t('minute')
                          : `${tokenUnitLabel} ${t('tokens')}`}
                      </span>
                    )}
                  </span>
                ))}
              </span>
              <div className='text-muted-foreground text-xs'>
                {!hasDurationPrice && (
                  <>
                    / {tokenUnitLabel} {t('tokens')}
                  </>
                )}
                {dynamicSummary.tierCount > 1 &&
                  ` · ${t('{{count}} tiers', {
                    count: dynamicSummary.tierCount,
                  })}`}
              </div>
            </div>
          )
        }

        const isTokenBased = isTokenBasedModel(model)

        if (isTokenBased) {
          const inputPrice = stripTrailingZeros(
            formatPrice(
              model,
              'input',
              tokenUnit,
              displayCurrency,
              selectedGroup
            )
          )
          const outputPrice = stripTrailingZeros(
            formatPrice(
              model,
              'output',
              tokenUnit,
              displayCurrency,
              selectedGroup
            )
          )

          return (
            <div className='space-y-1'>
              <dl className='grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 whitespace-normal tabular-nums'>
                <dt className='text-muted-foreground text-start'>
                  {t('Input')}
                </dt>
                <dd className='font-mono wrap-anywhere'>{inputPrice}</dd>
                <dt className='text-muted-foreground text-start'>
                  {t('Output')}
                </dt>
                <dd className='font-mono wrap-anywhere'>{outputPrice}</dd>
              </dl>
              <div className='text-muted-foreground text-xs'>
                / {tokenUnitLabel} {t('tokens')}
              </div>
            </div>
          )
        }

        const price = stripTrailingZeros(
          formatRequestPrice(model, displayCurrency, selectedGroup)
        )

        return (
          <div className='max-w-full min-w-0'>
            <span className='font-mono text-sm tabular-nums'>{price}</span>
            <div className='text-muted-foreground text-xs'>
              / {t('request')}
            </div>
          </div>
        )
      },
      size: 224,
      enableSorting: false,
    },

    // Cached price column (Vercel AI Gateway style)
    {
      id: 'cached_price',
      header: t('Cached'),
      cell: ({ row }) => {
        const model = row.original
        const dynamicSummary = getDynamicPricingSummary(model, {
          tokenUnit,
          displayCurrency,
          groupRatioMultiplier: getDynamicDisplayGroupRatio(
            model,
            selectedGroup
          ),
        })

        if (dynamicSummary) {
          if (dynamicSummary.isSpecialExpression) {
            return (
              <span className='text-muted-foreground/50 text-xs'>
                {t('Special billing expression')}
              </span>
            )
          }

          const cacheEntry = dynamicSummary.entries.find(
            (entry) => entry.field === 'cacheReadPrice'
          )
          if (!cacheEntry) {
            return <span className='text-muted-foreground text-xs'>—</span>
          }

          return (
            <div className='max-w-full min-w-0'>
              <span className='font-mono text-sm tabular-nums'>
                {stripTrailingZeros(cacheEntry.formatted)}
              </span>
              <div className='text-muted-foreground text-xs'>
                / {tokenUnitLabel}
              </div>
            </div>
          )
        }

        const isTokenBased = isTokenBasedModel(model)

        if (!isTokenBased || !hasCacheReadPrice(model, selectedGroup)) {
          return <span className='text-muted-foreground text-xs'>—</span>
        }

        const cachedPrice = stripTrailingZeros(
          formatPrice(model, 'cache', tokenUnit, displayCurrency, selectedGroup)
        )

        return (
          <div className='max-w-full min-w-0'>
            <span className='font-mono text-sm wrap-anywhere whitespace-normal tabular-nums'>
              {cachedPrice}
            </span>
            <div className='text-muted-foreground text-xs'>
              / {tokenUnitLabel}
            </div>
          </div>
        )
      },
      size: 110,
      enableSorting: false,
    },

    // Vendor column
    {
      accessorKey: 'vendor_name',
      header: t('Vendor'),
      cell: ({ row }) => {
        const model = row.original
        if (!model.vendor_name) {
          return <span className='text-muted-foreground/50 text-xs'>—</span>
        }
        const vendorIcon = model.vendor_icon
          ? getLobeIcon(model.vendor_icon, 12)
          : null
        return (
          <BadgeCell className='gap-1.5'>
            {vendorIcon}
            <StatusBadge
              label={model.vendor_name}
              autoColor={model.vendor_name}
              size='sm'
              copyable={false}
            />
          </BadgeCell>
        )
      },
      size: 130,
      enableSorting: false,
    },

    // Tags column
    {
      accessorKey: 'tags',
      header: t('Tags'),
      cell: ({ row }) => {
        const tags = parseTags(row.original.tags)
        return (
          <BadgeListCell
            items={tags.map((tag) => (
              <StatusBadge
                key={tag}
                label={tag}
                autoColor={tag}
                size='sm'
                copyable={false}
              />
            ))}
          />
        )
      },
      size: 140,
      enableSorting: false,
    },

    // Endpoints column
    {
      accessorKey: 'supported_endpoint_types',
      header: t('Endpoints'),
      cell: ({ row }) => {
        const endpoints = row.original.supported_endpoint_types || []
        return (
          <BadgeListCell
            items={endpoints.map((ep) => (
              <StatusBadge
                key={ep}
                label={getEndpointTypeLabel(ep, t)}
                autoColor={ep}
                size='sm'
                copyable={false}
              />
            ))}
          />
        )
      },
      size: 130,
      enableSorting: false,
    },

    // Latency column (perf-metrics summary; '—' when no data)
    {
      id: 'perf_latency',
      meta: { label: t('Latency') },
      header: t('Latency'),
      cell: ({ row }) => {
        const perf = getPerf(row.original.model_name)
        const display = getModelPerfDisplay(perf)
        const label = `${t('Average latency')} · 24h · ${t('All Groups')}: ${display.latency}`
        return (
          <span
            title={label}
            aria-label={label}
            className={
              display.latency === '—'
                ? 'text-muted-foreground font-mono text-sm tabular-nums'
                : 'font-mono text-sm tabular-nums'
            }
          >
            {display.latency}
          </span>
        )
      },
      size: 110,
      enableSorting: false,
    },

    // Throughput column (perf-metrics summary; '—' when no data)
    {
      id: 'perf_throughput',
      meta: { label: t('Throughput') },
      header: t('Throughput'),
      cell: ({ row }) => {
        const perf = getPerf(row.original.model_name)
        const display = getModelPerfDisplay(perf)
        const label = `${t('Throughput')} · 24h · ${t('All Groups')}: ${display.throughput}`
        return (
          <span
            title={label}
            aria-label={label}
            className={
              display.throughput === '—'
                ? 'text-muted-foreground font-mono text-sm tabular-nums'
                : 'font-mono text-sm tabular-nums'
            }
          >
            {display.throughput}
          </span>
        )
      },
      size: 120,
      enableSorting: false,
    },

    // Status column: recent success-rate bars + rate, same semantics as the
    // card view's ModelPerfBadge (healthy / degraded / outage).
    {
      id: 'perf_status',
      meta: { label: t('Status') },
      header: t('Status'),
      cell: ({ row }) => {
        const perf = getPerf(row.original.model_name)
        return (
          <div className='space-y-1'>
            <ModelRuntimeBadge state={row.original.runtime_state} />
            <ModelPerfStatus perf={perf} />
          </div>
        )
      },
      size: 130,
      enableSorting: false,
    },

    // Enable Groups column
    {
      accessorKey: 'enable_groups',
      header: t('Groups'),
      cell: ({ row }) => {
        const groups = row.original.enable_groups || []
        return (
          <BadgeListCell
            items={groups.map((group) => (
              <GroupBadge key={group} group={group} size='sm' />
            ))}
            tooltipClassName='max-w-[280px] p-2'
          />
        )
      },
      size: 130,
      enableSorting: false,
    },
  ]
}
