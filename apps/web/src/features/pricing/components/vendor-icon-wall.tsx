/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.
*/
import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'

import { getLobeIcon } from '@/lib/lobe-icon'
import { cn } from '@/lib/utils'

import { FILTER_ALL } from '../constants'
import type { PricingModel, PricingVendor } from '../types'

export interface VendorIconWallProps {
  vendors: PricingVendor[]
  models: PricingModel[]
  activeVendor: string
  onVendorChange: (value: string) => void
}

/** Vendor filters stay directly above the catalog on every viewport. */
export function VendorIconWall(props: VendorIconWallProps) {
  const { t } = useTranslation()
  const counted = useMemo(() => {
    const counts = new Map<string, number>()
    for (const model of props.models) {
      const vendor = model.vendor_name
      if (vendor) counts.set(vendor, (counts.get(vendor) ?? 0) + 1)
    }
    return props.vendors
      .map((vendor) => ({
        ...vendor,
        modelCount: counts.get(vendor.name) ?? 0,
      }))
      .filter((vendor) => vendor.modelCount > 0)
      .sort((a, b) => b.modelCount - a.modelCount)
  }, [props.models, props.vendors])

  if (counted.length === 0) {
    return null
  }

  const isAll = props.activeVendor === FILTER_ALL || !props.activeVendor

  return (
    <section aria-label={t('Browse by vendor')} className='mb-2 sm:mb-4'>
      <ul className='-mx-5 flex snap-x scroll-px-5 flex-nowrap gap-1 overflow-x-auto overscroll-x-contain px-5 py-1 sm:mx-0 sm:flex-wrap sm:overflow-visible sm:px-0'>
        <li className='shrink-0 snap-start'>
          <button
            type='button'
            onClick={() => props.onVendorChange(FILTER_ALL)}
            aria-pressed={isAll}
            className={cn(
              'focus-visible:ring-ring/50 inline-flex min-h-11 items-center gap-2 rounded-lg px-3 text-sm sm:min-h-10 whitespace-nowrap transition-colors outline-none focus-visible:ring-2 motion-reduce:transition-none',
              isAll
                ? 'bg-primary/10 text-primary font-semibold'
                : 'text-muted-foreground hover:bg-muted/60 hover:text-foreground'
            )}
          >
            {t('All Vendors')}
          </button>
        </li>
        {counted.map((vendor) => {
          const active = props.activeVendor === vendor.name
          return (
            <li key={vendor.id ?? vendor.name} className='shrink-0 snap-start'>
              <button
                type='button'
                onClick={() =>
                  props.onVendorChange(active ? FILTER_ALL : vendor.name)
                }
                aria-pressed={active}
                title={t('{{count}} models', { count: vendor.modelCount })}
                className={cn(
                  'group focus-visible:ring-ring/50 inline-flex min-h-11 items-center gap-2 rounded-lg px-3 text-sm sm:min-h-10 whitespace-nowrap transition-colors outline-none focus-visible:ring-2 motion-reduce:transition-none',
                  active
                    ? 'bg-primary/10 text-primary font-semibold'
                    : 'text-muted-foreground hover:bg-muted/60 hover:text-foreground'
                )}
              >
                {vendor.icon && (
                  <span className='shrink-0' aria-hidden='true'>
                    {getLobeIcon(vendor.icon, 18)}
                  </span>
                )}
                <span className='max-w-[9rem] truncate'>{vendor.name}</span>
                <span className='text-xs tabular-nums'>
                  {vendor.modelCount}
                </span>
              </button>
            </li>
          )
        })}
      </ul>
    </section>
  )
}
