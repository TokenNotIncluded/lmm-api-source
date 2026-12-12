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
import { ArrowUpDown, Check, Filter, Grid2X2, Table2, X } from 'lucide-react'
import { useCallback, useState } from 'react'
import { useTranslation } from 'react-i18next'

import {
  sideDrawerContentClassName,
  sideDrawerFooterClassName,
  sideDrawerFormClassName,
  sideDrawerHeaderClassName,
} from '@/components/drawer-layout'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetFooter,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from '@/components/ui/sheet'
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from '@/components/ui/tooltip'
import { cn } from '@/lib/utils'

import {
  FILTER_ALL,
  VIEW_MODES,
  getEndpointTypeLabels,
  getQuotaTypeLabels,
  type EndpointTypeOption,
  type QuotaTypeOption,
  getSortLabels,
  type SortOption,
  type ViewMode,
} from '../constants'
import {
  hasCurrentPricingContext,
  getPricingBasisLabel,
} from '../lib/pricing-context'
import type {
  PricingModel,
  PricingVendor,
  TokenUnit,
  PriceDisplayCurrency,
} from '../types'
import { PricingContextLabel } from './pricing-context-label'
import { PricingSidebar } from './pricing-sidebar'

import '../pricing-editorial.css'

type SegmentOption = {
  value: string
  label?: string
  icon?: React.ComponentType<{ className?: string }>
  tooltip?: string
}

export interface PricingToolbarProps {
  search?: React.ReactNode
  filteredCount: number
  totalCount?: number
  sortBy: string
  onSortChange: (value: string) => void
  tokenUnit: TokenUnit
  onTokenUnitChange: (value: TokenUnit) => void
  displayCurrency: PriceDisplayCurrency
  onDisplayCurrencyChange: (value: PriceDisplayCurrency) => void
  viewMode: ViewMode
  onViewModeChange: (value: ViewMode) => void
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
  activeFilterCount: number
  onClearFilters: () => void
}

function SegmentedControl(props: {
  options: SegmentOption[]
  value: string
  onChange: (value: string) => void
  ariaLabel: string
}) {
  return (
    <div
      role='group'
      aria-label={props.ariaLabel}
      className='pricing-segment bg-muted/60 inline-flex min-h-11 shrink-0 items-center rounded-lg p-0.5 sm:h-9 sm:min-h-0'
    >
      {props.options.map((option) => {
        const Icon = option.icon
        const isActive = option.value === props.value
        const button = (
          <button
            key={option.value}
            type='button'
            onClick={() => props.onChange(option.value)}
            aria-pressed={isActive}
            aria-label={option.tooltip || option.label}
            className={cn(
              'focus-visible:ring-ring/50 inline-flex h-full min-h-11 items-center justify-center rounded-md text-xs font-medium transition-colors outline-none focus-visible:ring-2 sm:min-h-0 motion-reduce:transition-none',
              Icon && !option.label ? 'w-11 sm:w-7' : 'gap-1.5 px-3',
              isActive
                ? 'bg-background text-primary font-semibold'
                : 'text-muted-foreground hover:text-foreground'
            )}
          >
            {Icon && <Icon className='size-3.5' aria-hidden='true' />}
            {option.label}
          </button>
        )

        if (!option.tooltip) {
          return button
        }

        return (
          <Tooltip key={option.value}>
            <TooltipTrigger render={button} />
            <TooltipContent side='bottom' className='text-xs'>
              {option.tooltip}
            </TooltipContent>
          </Tooltip>
        )
      })}
    </div>
  )
}

export function PricingToolbar(props: PricingToolbarProps) {
  const { t } = useTranslation()
  const [filtersOpen, setFiltersOpen] = useState(false)
  const sortLabels = getSortLabels(t)
  const sortLabel = sortLabels[props.sortBy as SortOption]
  const filters = [
    {
      label: t('Vendor'),
      value: props.vendorFilter,
      clear: props.onVendorChange,
    },
    {
      label: t('Group'),
      value: props.groupFilter,
      clear: props.onGroupChange,
    },
    {
      label: t('Pricing Type'),
      value: props.quotaTypeFilter,
      display: getQuotaTypeLabels(t)[props.quotaTypeFilter as QuotaTypeOption],
      clear: props.onQuotaTypeChange,
    },
    {
      label: t('Endpoint Type'),
      value: props.endpointTypeFilter,
      display:
        getEndpointTypeLabels(t)[
          props.endpointTypeFilter as EndpointTypeOption
        ],
      clear: props.onEndpointTypeChange,
    },
    {
      label: t('Tag'),
      value: props.tagFilter,
      clear: props.onTagChange,
    },
  ].filter((filter) => filter.value !== FILTER_ALL)
  const resultCount = (
    <span
      className='text-muted-foreground inline-flex max-w-full flex-wrap items-baseline gap-x-1.5 text-xs tabular-nums sm:text-sm'
      role='status'
    >
      <span className='text-foreground font-semibold'>
        {props.filteredCount.toLocaleString()}
      </span>
      {props.totalCount != null && props.filteredCount !== props.totalCount && (
        <span>/ {props.totalCount.toLocaleString()}</span>
      )}
      {props.filteredCount === 1 ? t('model') : t('models')}
    </span>
  )
  const contextModel = props.models.find(hasCurrentPricingContext)
  const sharedContextModel =
    contextModel &&
    props.models.every(
      (model) =>
        getPricingBasisLabel(model) === getPricingBasisLabel(contextModel)
    )
      ? contextModel
      : undefined

  const handleTokenUnitChange = useCallback(
    (value: string) => props.onTokenUnitChange(value as TokenUnit),
    [props]
  )

  const handleViewModeChange = useCallback(
    (value: string) => props.onViewModeChange(value as ViewMode),
    [props]
  )

  const handleDisplayCurrencyChange = useCallback(
    (value: string) =>
      props.onDisplayCurrencyChange(value as PriceDisplayCurrency),
    [props]
  )

  return (
    <Sheet open={filtersOpen} onOpenChange={setFiltersOpen}>
      <div className='pricing-toolbar bg-background sticky z-40 py-2.5 sm:py-3'>
        <div className='flex min-w-0 flex-col gap-2 xl:flex-row xl:items-center xl:gap-3'>
          <div className='flex min-w-0 flex-1 items-center gap-2'>
            {props.search}
            <SheetTrigger
              render={
                <Button
                  type='button'
                  variant='outline'
                  size='sm'
                  className='h-11 gap-1.5 sm:h-7'
                />
              }
            >
              <Filter className='size-4' />
              {t('Filter')}
              {props.activeFilterCount > 0 && (
                <Badge className='ml-0.5 size-5 justify-center p-0 text-[10px]'>
                  {props.activeFilterCount}
                </Badge>
              )}
            </SheetTrigger>
          </div>
          <div className='flex min-w-0 items-center justify-end gap-2 sm:flex-wrap xl:flex-nowrap'>
            <div className='me-auto min-w-0 text-xs sm:hidden'>
              {resultCount}
            </div>
            <div className='me-auto hidden items-center gap-2 sm:flex xl:me-0'>
              <SegmentedControl
                options={[
                  { value: 'USD', label: 'USD' },
                  { value: 'CNY', label: 'CNY' },
                  { value: 'CREDIT', label: 'CREDIT' },
                ]}
                value={props.displayCurrency}
                onChange={handleDisplayCurrencyChange}
                ariaLabel={t('Display currency')}
              />
              <SegmentedControl
                options={[
                  { value: 'M', label: '/1M' },
                  { value: 'K', label: '/1K' },
                ]}
                value={props.tokenUnit}
                onChange={handleTokenUnitChange}
                ariaLabel={t('Token unit')}
              />
            </div>

            <DropdownMenu>
              <DropdownMenuTrigger
                render={
                  <Button
                    type='button'
                    variant='outline'
                    size='sm'
                    className='h-11 min-w-0 shrink gap-1.5 px-2 text-xs sm:h-8 sm:shrink-0 sm:px-3'
                  />
                }
              >
                <ArrowUpDown className='size-3.5 shrink-0' />
                <span className='truncate'>
                  {typeof sortLabel === 'string' ? sortLabel : t('Sort')}
                </span>
              </DropdownMenuTrigger>
              <DropdownMenuContent
                align='end'
                className='w-64 max-w-[calc(100vw-2rem)]'
              >
                {Object.entries(sortLabels).map(([value, label]) => (
                  <DropdownMenuItem
                    key={value}
                    onClick={() => props.onSortChange(value)}
                    className='min-h-11 gap-2 whitespace-normal sm:min-h-8'
                  >
                    <Check
                      className={cn(
                        'size-4 shrink-0',
                        props.sortBy === value ? 'opacity-100' : 'opacity-0'
                      )}
                    />
                    {label}
                  </DropdownMenuItem>
                ))}
              </DropdownMenuContent>
            </DropdownMenu>

            <SegmentedControl
              options={[
                {
                  value: VIEW_MODES.CARD,
                  icon: Grid2X2,
                  tooltip: t('Card view'),
                },
                {
                  value: VIEW_MODES.TABLE,
                  icon: Table2,
                  tooltip: t('Table view'),
                },
              ]}
              value={props.viewMode}
              onChange={handleViewModeChange}
              ariaLabel={t('View mode')}
            />
          </div>
        </div>
        {filters.length > 0 && (
          <div
            role='group'
            aria-label={t('Filters active')}
            className='mt-2 flex items-center gap-2 overflow-x-auto py-0.5'
          >
            {filters.map((filter) => (
              <button
                key={filter.label}
                type='button'
                onClick={() => filter.clear(FILTER_ALL)}
                aria-label={`${t('Remove')} ${filter.label} ${typeof filter.display === 'string' ? filter.display : filter.value}`}
                className='bg-primary/10 text-primary focus-visible:ring-ring inline-flex min-h-11 max-w-full shrink-0 items-center gap-2 rounded-lg px-3 text-xs focus-visible:ring-2 focus-visible:ring-inset sm:min-h-8'
              >
                <span className='truncate'>
                  {filter.label} ·{' '}
                  {typeof filter.display === 'string'
                    ? filter.display
                    : filter.value}
                </span>
                <X className='size-3.5 shrink-0' aria-hidden='true' />
              </button>
            ))}
            {filters.length > 1 && (
              <Button
                type='button'
                variant='ghost'
                size='sm'
                className='min-h-11 shrink-0 sm:min-h-8'
                onClick={props.onClearFilters}
              >
                {t('Clear filters')}
              </Button>
            )}
          </div>
        )}
      </div>

      <div className='mb-3 flex flex-wrap items-baseline justify-between gap-x-5 gap-y-2 pt-1 sm:mb-4'>
        <div className='hidden sm:block'>{resultCount}</div>
        <div
          role='note'
          className='text-muted-foreground min-w-0 text-xs leading-5'
        >
          {sharedContextModel && (
            <PricingContextLabel
              model={sharedContextModel}
              className='me-2 inline font-medium'
            />
          )}
          {t(
            props.models.some(
              (model) => model.group_prices || hasCurrentPricingContext(model)
            )
              ? 'Prices include the selected group factors. Select a group to compare its rates.'
              : 'Groups filter model availability only. Prices always use the base price (1×).'
          )}
        </div>
      </div>

      <SheetContent
        side='right'
        className={sideDrawerContentClassName('sm:max-w-md')}
      >
        <SheetHeader className={sideDrawerHeaderClassName('max-sm:border-b-0')}>
          <SheetTitle>{t('Filter')}</SheetTitle>
          <SheetDescription className='sr-only'>
            {t('Filter models by provider, group, type, endpoint, and tags.')}
          </SheetDescription>
        </SheetHeader>
        <div className={sideDrawerFormClassName('gap-0 max-sm:pt-0')}>
          <div className='border-border/60 mb-4 flex flex-wrap gap-3 border-t pt-4 sm:hidden'>
            <div className='space-y-2'>
              <p className='text-muted-foreground text-xs font-medium'>
                {t('Display currency')}
              </p>
              <SegmentedControl
                options={[
                  { value: 'USD', label: 'USD' },
                  { value: 'CNY', label: 'CNY' },
                  { value: 'CREDIT', label: 'CREDIT' },
                ]}
                value={props.displayCurrency}
                onChange={handleDisplayCurrencyChange}
                ariaLabel={t('Display currency')}
              />
            </div>
            <div className='space-y-2'>
              <p className='text-muted-foreground text-xs font-medium'>
                {t('Token unit')}
              </p>
              <SegmentedControl
                options={[
                  { value: 'M', label: '/1M' },
                  { value: 'K', label: '/1K' },
                ]}
                value={props.tokenUnit}
                onChange={handleTokenUnitChange}
                ariaLabel={t('Token unit')}
              />
            </div>
          </div>
          <PricingSidebar
            quotaTypeFilter={props.quotaTypeFilter}
            endpointTypeFilter={props.endpointTypeFilter}
            vendorFilter={props.vendorFilter}
            groupFilter={props.groupFilter}
            tagFilter={props.tagFilter}
            onQuotaTypeChange={props.onQuotaTypeChange}
            onEndpointTypeChange={props.onEndpointTypeChange}
            onVendorChange={props.onVendorChange}
            onGroupChange={props.onGroupChange}
            onTagChange={props.onTagChange}
            vendors={props.vendors}
            vendorModels={props.vendorModels}
            groups={props.groups}
            groupRatios={props.groupRatios}
            tags={props.tags}
            models={props.models}
            hasActiveFilters={props.hasActiveFilters}
            onClearFilters={props.onClearFilters}
            className='border-0 bg-transparent p-0 shadow-none'
          />
        </div>
        <SheetFooter
          className={sideDrawerFooterClassName(
            'flex-row items-center justify-between sm:justify-between'
          )}
        >
          {resultCount}
          <SheetClose
            render={<Button type='button' className='min-h-11 px-6' />}
          >
            {t('Done')}
          </SheetClose>
        </SheetFooter>
      </SheetContent>
    </Sheet>
  )
}
