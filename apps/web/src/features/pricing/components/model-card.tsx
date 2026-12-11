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
import { Check, ChevronRight, Copy, Plus } from 'lucide-react'
import { memo, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard'
import { getLobeIcon } from '@/lib/lobe-icon'
import { cn } from '@/lib/utils'

import { DEFAULT_TOKEN_UNIT, getEndpointTypeLabel } from '../constants'
import {
  getDynamicDisplayGroupRatio,
  getDynamicPricingSummary,
} from '../lib/dynamic-price'
import { parseTags } from '../lib/filters'
import { MAX_COMPARE_MODELS } from '../lib/model-compare'
import { getDisplayPriceGroup, isTokenBasedModel } from '../lib/model-helpers'
import type { ModelPerfBadgeData } from '../lib/model-perf'
import {
  formatPrice,
  formatRequestPrice,
  hasCacheReadPrice,
} from '../lib/price'
import { getUpstreamCostPrice } from '../lib/upstream-cost'
import type { PricingModel, TokenUnit, PriceDisplayCurrency } from '../types'
import { ModelBillingModeBadge } from './model-billing-mode-badge'
import { ModelPerfBadge } from './model-perf-badge'
import { ModelRuntimeBadge } from './model-runtime-badge'
import { PricingContextLabel } from './pricing-context-label'
import { UpstreamCostPricing } from './upstream-cost-pricing'

export interface ModelCardProps {
  model: PricingModel
  showVendor?: boolean
  onClick: () => void
  tokenUnit?: TokenUnit
  displayCurrency?: PriceDisplayCurrency
  selectedGroup?: string
  perf?: ModelPerfBadgeData
  compareSelected?: boolean
  /** True when the compare tray is full and this card is not in it. */
  compareFull?: boolean
  onToggleCompare?: (modelName: string) => void
}

export const ModelCard = memo(function ModelCard(props: ModelCardProps) {
  const { t } = useTranslation()
  const { copyToClipboard } = useCopyToClipboard()
  const tokenUnit = props.tokenUnit ?? DEFAULT_TOKEN_UNIT
  const displayCurrency = props.displayCurrency ?? 'USD'
  const isTokenBased = isTokenBasedModel(props.model)
  const tokenUnitLabel = tokenUnit === 'K' ? '1K' : '1M'
  const tags = parseTags(props.model.tags)
  const groups = props.model.enable_groups || []
  const endpoints = props.model.supported_endpoint_types || []
  const modelIconKey = props.model.icon || props.model.vendor_icon
  const modelIcon = modelIconKey ? getLobeIcon(modelIconKey, 28) : null
  const initial = props.model.model_name?.charAt(0).toUpperCase() || '?'
  const isDynamicPricing =
    props.model.billing_mode === 'tiered_expr' &&
    Boolean(props.model.billing_expr)
  const hasUpstreamPrice = Boolean(
    getUpstreamCostPrice(props.model, props.selectedGroup)
  )
  const hasCachedPrice =
    isTokenBased && hasCacheReadPrice(props.model, props.selectedGroup)
  const dynamicSummary = isDynamicPricing
    ? getDynamicPricingSummary(props.model, {
        tokenUnit,
        displayCurrency,
        groupRatioMultiplier: getDynamicDisplayGroupRatio(
          props.model,
          props.selectedGroup
        ),
      })
    : null
  const dynamicCardEntries = dynamicSummary
    ? [
        ...dynamicSummary.primaryEntries,
        ...dynamicSummary.secondaryEntries.filter(
          (entry) => entry.field === 'cacheReadPrice' && entry.unit === 'tokens'
        ),
      ]
    : []
  const hasDurationPrice = dynamicSummary?.entries.some(
    (entry) => entry.unit === 'minute'
  )

  const primaryGroup = getDisplayPriceGroup(props.model, props.selectedGroup)
  const bottomTags = [
    ...new Set([
      ...endpoints
        .slice(0, 2)
        .map((endpoint) => getEndpointTypeLabel(endpoint, t)),
      ...tags.slice(0, 2),
    ]),
  ]
  const hiddenCount =
    Math.max(groups.length - 1, 0) +
    Math.max(endpoints.length - 2, 0) +
    Math.max(tags.length - 2, 0)

  const handleCopy = (e: React.MouseEvent) => {
    e.stopPropagation()
    copyToClipboard(props.model.model_name || '')
  }

  let priceSummary: ReactNode
  if (hasUpstreamPrice) {
    priceSummary = (
      <UpstreamCostPricing
        model={props.model}
        selectedGroup={props.selectedGroup}
      />
    )
  } else if (dynamicSummary) {
    if (dynamicSummary.isSpecialExpression) {
      priceSummary = (
        <span className='min-w-0'>
          <span className='forge-price-warning-text'>
            {t('Special billing expression')}
          </span>
          <code className='text-muted-foreground mt-0.5 line-clamp-1 block font-mono text-xs break-all'>
            {dynamicSummary.rawExpression}
          </code>
        </span>
      )
    } else if (dynamicCardEntries.length > 0) {
      priceSummary = (
        <>
          {dynamicCardEntries.map((entry) => (
            <span
              key={entry.key}
              className='text-muted-foreground min-w-0 flex-[1_1_5.25rem] wrap-anywhere'
            >
              {t(entry.shortLabel)}{' '}
              <span className='text-foreground mt-1 block text-base font-semibold tracking-tight wrap-anywhere'>
                {entry.formatted}
                {hasDurationPrice && (
                  <span className='text-muted-foreground ml-1 text-xs font-normal'>
                    / {entry.unit === 'minute' ? t('minute') : tokenUnitLabel}
                  </span>
                )}
              </span>
            </span>
          ))}
        </>
      )
    } else {
      priceSummary = (
        <span className='text-muted-foreground text-sm'>
          {t('Tiered pricing')}
        </span>
      )
    }
  } else if (isTokenBased) {
    priceSummary = (
      <>
        <span className='text-muted-foreground min-w-0 flex-[1_1_5.25rem] wrap-anywhere'>
          {t('Input')}{' '}
          <span className='text-foreground mt-1 block text-base font-semibold tracking-tight wrap-anywhere'>
            {formatPrice(
              props.model,
              'input',
              tokenUnit,
              displayCurrency,
              props.selectedGroup
            )}
          </span>
        </span>
        <span className='text-muted-foreground min-w-0 flex-[1_1_5.25rem] wrap-anywhere'>
          {t('Output')}{' '}
          <span className='text-foreground mt-1 block text-base font-semibold tracking-tight wrap-anywhere'>
            {formatPrice(
              props.model,
              'output',
              tokenUnit,
              displayCurrency,
              props.selectedGroup
            )}
          </span>
        </span>
        {hasCachedPrice && (
          <span className='text-muted-foreground min-w-0 flex-[1_1_5.25rem] wrap-anywhere'>
            {t('Cached')}{' '}
            <span className='text-foreground mt-1 block text-base font-semibold tracking-tight wrap-anywhere'>
              {formatPrice(
                props.model,
                'cache',
                tokenUnit,
                displayCurrency,
                props.selectedGroup
              )}
            </span>
          </span>
        )}
      </>
    )
  } else if (props.model.quota_type === 2) {
    priceSummary = (
      <span className='text-muted-foreground text-sm'>{t('Image prices')}</span>
    )
  } else {
    priceSummary = (
      <span className='text-muted-foreground min-w-0 flex-[1_1_5.25rem] wrap-anywhere'>
        <span className='text-foreground text-base font-semibold tracking-tight wrap-anywhere'>
          {formatRequestPrice(
            props.model,
            displayCurrency,
            props.selectedGroup
          )}
        </span>{' '}
        / {t('request')}
      </span>
    )
  }

  return (
    <div
      className={cn(
        'bg-card/75 text-card-foreground hover:bg-card focus-within:bg-card flex min-w-0 flex-col rounded-2xl p-4 transition-colors duration-200 motion-reduce:transition-none sm:p-5',
        props.compareSelected && 'ring-primary/50 ring-2'
      )}
    >
      <div className='flex min-w-0 items-center gap-2.5'>
        <div
          className='flex size-8 shrink-0 items-center justify-center'
          aria-hidden='true'
        >
          {modelIcon || (
            <span className='text-muted-foreground text-sm font-bold'>
              {initial}
            </span>
          )}
        </div>
        <div className='min-w-0 flex-1'>
          {props.showVendor && props.model.vendor_name && (
            <p className='text-muted-foreground text-xs wrap-anywhere'>
              {props.model.vendor_name}
            </p>
          )}
          <h3 className='text-foreground text-base leading-snug font-semibold tracking-tight'>
            <button
              type='button'
              onClick={props.onClick}
              className='hover:text-primary focus-visible:ring-ring min-h-11 max-w-full rounded-sm text-start wrap-anywhere focus-visible:ring-2 sm:min-h-8'
            >
              {props.model.model_name}
            </button>
          </h3>
        </div>
        <button
          type='button'
          onClick={handleCopy}
          className='text-muted-foreground hover:text-foreground hover:bg-muted focus-visible:ring-ring/50 inline-flex min-h-11 min-w-11 items-center justify-center rounded-md p-0 transition-colors outline-none focus-visible:ring-2 motion-reduce:transition-none sm:min-h-8 sm:min-w-8'
          title={t('Copy')}
          aria-label={`${t('Copy')} ${props.model.model_name}`}
        >
          <Copy className='size-4' aria-hidden='true' />
        </button>
      </div>

      <div
        data-slot='model-price-summary'
        className='my-4 flex min-w-0 flex-wrap items-start gap-x-3 gap-y-2 text-xs tabular-nums'
      >
        <div className='text-muted-foreground flex w-full flex-wrap items-center gap-2'>
          <PricingContextLabel model={props.model} />
          {!hasDurationPrice &&
            !hasUpstreamPrice &&
            (dynamicSummary
              ? dynamicCardEntries.some((entry) => entry.unit === 'tokens')
              : isTokenBased) && <span>/ {tokenUnitLabel}</span>}
        </div>
        {priceSummary}
      </div>

      {props.model.description && (
        <p className='text-muted-foreground mb-4 line-clamp-2 text-[13px] leading-5 wrap-anywhere'>
          {props.model.description}
        </p>
      )}

      <div className='mt-auto space-y-2'>
        <div className='flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1'>
          {primaryGroup && (
            <span className='text-muted-foreground text-sm font-medium wrap-anywhere'>
              {primaryGroup}
            </span>
          )}
          <ModelBillingModeBadge
            model={props.model}
            selectedGroup={props.selectedGroup}
          />
          <ModelRuntimeBadge state={props.model.runtime_state} />
        </div>
        <div className='flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1'>
          {bottomTags.map((item) => (
            <span
              key={item}
              className='text-muted-foreground text-xs wrap-anywhere'
            >
              {item}
            </span>
          ))}
          {hiddenCount > 0 && (
            <span className='text-muted-foreground text-xs'>
              +{hiddenCount}
            </span>
          )}
        </div>
        <ModelPerfBadge perf={props.perf} className='pt-1' />
      </div>

      <div className='mt-4 flex flex-wrap items-center justify-end gap-1'>
        {props.onToggleCompare && (
          <button
            type='button'
            onClick={() => props.onToggleCompare?.(props.model.model_name)}
            disabled={props.compareFull && !props.compareSelected}
            aria-pressed={Boolean(props.compareSelected)}
            title={
              props.compareFull && !props.compareSelected
                ? t('Compare up to {{count}} models', {
                    count: MAX_COMPARE_MODELS,
                  })
                : undefined
            }
            className={cn(
              'me-auto inline-flex min-h-11 items-center gap-1.5 rounded-md px-3 py-2.5 text-xs font-medium transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-40 motion-reduce:transition-none sm:min-h-8 sm:py-1.5',
              props.compareSelected
                ? 'bg-primary/10 text-foreground'
                : 'text-muted-foreground hover:text-foreground hover:bg-muted'
            )}
          >
            {props.compareSelected ? (
              <Check className='size-3.5' aria-hidden='true' />
            ) : (
              <Plus className='size-3.5' aria-hidden='true' />
            )}
            {t('Compare')}
          </button>
        )}
        <button
          type='button'
          onClick={props.onClick}
          className='group/details text-primary hover:bg-primary/10 focus-visible:ring-ring/50 inline-flex min-h-11 items-center gap-1 rounded-md px-3 py-2.5 text-xs font-medium transition-colors outline-none focus-visible:ring-2 motion-reduce:transition-none sm:min-h-8 sm:py-1.5'
        >
          {t('Details')}
          <ChevronRight
            className='size-3.5 motion-safe:transition-transform motion-safe:group-hover/details:translate-x-0.5 motion-safe:group-focus-visible/details:translate-x-0.5'
            aria-hidden='true'
          />
        </button>
      </div>
    </div>
  )
})
