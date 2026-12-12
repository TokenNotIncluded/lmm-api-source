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
import { Check, ChevronDown, RotateCcw } from 'lucide-react'
import { type ReactNode, useMemo } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from '@/components/ui/collapsible'
import { getLobeIcon } from '@/lib/lobe-icon'
import { cn } from '@/lib/utils'

import {
  ENDPOINT_TYPES,
  FILTER_ALL,
  QUOTA_TYPES,
  getEndpointTypeLabels,
  getQuotaTypeLabels,
} from '../constants'
import { getModelQuotaType, parseTags } from '../lib/filters'
import type { PricingModel, PricingVendor } from '../types'

import '../pricing-editorial.css'

type FilterOption = {
  value: string
  label: string
  count?: number
  suffix?: string
  icon?: ReactNode
}

type FilterSectionProps = {
  title: string
  value: string
  options: FilterOption[]
  onChange: (value: string) => void
}

export interface PricingSidebarProps {
  quotaTypeFilter: string
  endpointTypeFilter: string
  vendorFilter: string
  groupFilter: string
  tagFilter: string
  onQuotaTypeChange: (value: string) => void
  onEndpointTypeChange: (value: string) => void
  onVendorChange: (value: string) => void
  onGroupChange: (value: string) => void
  onTagChange: (value: string) => void
  vendors: PricingVendor[]
  vendorModels?: PricingModel[]
  groups: string[]
  groupRatios?: Record<string, number>
  tags: string[]
  models: PricingModel[]
  hasActiveFilters: boolean
  onClearFilters: () => void
  className?: string
}

function countOptions(models: PricingModel[], vendorModels: PricingModel[]) {
  const vendors = new Map<string, number>()
  const quotas = new Map<string, number>()
  const tags = new Map<string, number>()
  const endpoints = new Map<string, number>()

  function count(counts: Map<string, number>, key: string | undefined) {
    if (key) counts.set(key, (counts.get(key) ?? 0) + 1)
  }

  for (const model of vendorModels) count(vendors, model.vendor_name)
  for (const model of models) {
    count(quotas, getModelQuotaType(model))
    // A model contributes at most once to each option.
    for (const tag of new Set(parseTags(model.tags?.toLowerCase()))) {
      count(tags, tag)
    }
    for (const endpoint of new Set(model.supported_endpoint_types)) {
      count(endpoints, endpoint)
    }
  }

  return { vendors, quotas, tags, endpoints }
}

function FilterChip(props: {
  option: FilterOption
  active: boolean
  onClick: () => void
}) {
  return (
    <button
      type='button'
      onClick={props.onClick}
      aria-pressed={props.active}
      className={cn(
        'pricing-filter-option group focus-visible:ring-ring/50 inline-flex min-h-11 max-w-full items-center gap-1.5 rounded-md border px-3 py-2 text-xs font-medium transition-colors outline-none focus-visible:ring-2 sm:min-h-9 motion-reduce:transition-none',
        props.active
          ? 'border-transparent bg-primary/10 text-primary'
          : 'border-transparent bg-muted/50 text-muted-foreground hover:bg-muted hover:text-foreground'
      )}
      title={props.option.label}
    >
      {props.active && (
        <Check className='size-3.5 shrink-0' aria-hidden='true' />
      )}
      {props.option.icon && (
        <span className='shrink-0'>{props.option.icon}</span>
      )}
      <span className='text-start wrap-anywhere'>{props.option.label}</span>
      {(props.option.suffix || props.option.count != null) && (
        <span className='shrink-0 text-xs tabular-nums'>
          {props.option.suffix ?? props.option.count}
        </span>
      )}
    </button>
  )
}

function FilterSection(props: FilterSectionProps) {
  return (
    <Collapsible defaultOpen className='pb-3 last:pb-5'>
      <CollapsibleTrigger className='group focus-visible:ring-ring/50 flex min-h-11 w-full items-center justify-between rounded-sm py-2.5 text-left outline-none focus-visible:ring-2'>
        <span className='text-foreground text-sm font-semibold'>
          {props.title}
        </span>
        <ChevronDown className='text-muted-foreground size-4 transition-transform group-data-[panel-open]:rotate-180 motion-reduce:transition-none' />
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className='flex flex-wrap gap-2'>
          {props.options.map((option) => (
            <FilterChip
              key={option.value}
              option={option}
              active={props.value === option.value}
              onClick={() => props.onChange(option.value)}
            />
          ))}
        </div>
      </CollapsibleContent>
    </Collapsible>
  )
}

export function PricingSidebar(props: PricingSidebarProps) {
  const { t } = useTranslation()
  const vendorModels = props.vendorModels ?? props.models
  const counts = useMemo(
    () => countOptions(props.models, vendorModels),
    [props.models, vendorModels]
  )
  const quotaTypeLabels = getQuotaTypeLabels(t)
  const endpointTypeLabels = getEndpointTypeLabels(t)

  const vendorOptions: FilterOption[] = [
    {
      value: FILTER_ALL,
      label: t('All Vendors'),
      count: vendorModels.length,
    },
    ...props.vendors
      .map((vendor) => ({
        value: vendor.name,
        label: vendor.name,
        count: counts.vendors.get(vendor.name) ?? 0,
        icon: vendor.icon ? getLobeIcon(vendor.icon, 14) : undefined,
      }))
      .filter(
        (vendor) => vendor.count > 0 || vendor.value === props.vendorFilter
      ),
  ]

  const groupOptions: FilterOption[] = [
    {
      value: FILTER_ALL,
      label: t('All Groups'),
    },
    ...props.groups.map((group) => ({
      value: group,
      label: group,
    })),
  ]

  const quotaOptions = Object.entries(quotaTypeLabels).map(
    ([value, label]) => ({
      value,
      label,
      count:
        value === QUOTA_TYPES.ALL
          ? props.models.length
          : (counts.quotas.get(value) ?? 0),
    })
  )

  const tagOptions: FilterOption[] = [
    {
      value: FILTER_ALL,
      label: t('All Tags'),
      count: props.models.length,
    },
    ...props.tags.map((tag) => ({
      value: tag,
      label: tag,
      count: counts.tags.get(tag.toLowerCase()) ?? 0,
    })),
  ]

  const endpointOptions = Object.entries(endpointTypeLabels).map(
    ([value, label]) => ({
      value,
      label,
      count:
        value === ENDPOINT_TYPES.ALL
          ? props.models.length
          : (counts.endpoints.get(value) ?? 0),
    })
  )

  return (
    <aside className={cn('pricing-sidebar min-w-0 p-4', props.className)}>
      <div className='mb-2 flex flex-wrap items-center justify-between gap-2'>
        <p className='text-muted-foreground min-w-0 flex-[1_1_10rem] text-sm leading-relaxed'>
          {t('Refine models by provider, group, type, and tags.')}
        </p>
        <Button
          type='button'
          variant='ghost'
          size='sm'
          onClick={props.onClearFilters}
          disabled={!props.hasActiveFilters}
          className='min-h-11 gap-1.5 px-2 text-sm sm:min-h-9'
        >
          <RotateCcw className='size-3.5' />
          {t('Reset')}
        </Button>
      </div>

      <div className='space-y-2'>
        <FilterSection
          title={t('Available groups')}
          value={props.groupFilter}
          options={groupOptions}
          onChange={props.onGroupChange}
        />
        <FilterSection
          title={t('All Vendors')}
          value={props.vendorFilter}
          options={vendorOptions}
          onChange={props.onVendorChange}
        />
        <FilterSection
          title={t('Model Tags')}
          value={props.tagFilter}
          options={tagOptions}
          onChange={props.onTagChange}
        />
        <FilterSection
          title={t('Pricing Type')}
          value={props.quotaTypeFilter}
          options={quotaOptions}
          onChange={props.onQuotaTypeChange}
        />
        <FilterSection
          title={t('Endpoint Type')}
          value={props.endpointTypeFilter}
          options={endpointOptions}
          onChange={props.onEndpointTypeChange}
        />
      </div>
    </aside>
  )
}
