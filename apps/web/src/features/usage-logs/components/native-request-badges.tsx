/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useTranslation } from 'react-i18next'

import { StatusBadge } from '@/components/status-badge'

import type { UsageLog } from '../data/schema'
import { routeProtocolDirection } from '../lib/failure-facts'
import {
  type nativeRequestStates,
  requestResultLabels,
  settlementStatusLabels,
} from '../lib/receipt-state'

export function NativeRequestBadges({
  states,
  routeAttempts,
}: {
  routeAttempts?: UsageLog['route_attempts']
  states: NonNullable<ReturnType<typeof nativeRequestStates>>
}) {
  const { t } = useTranslation()
  const { result, settlement, inProgress, reconciling } = states
  const settlementLabel = reconciling
    ? 'Reconciling'
    : settlement
      ? settlementStatusLabels[settlement]
      : 'Not recorded'
  const directions = new Set(
    routeAttempts
      ?.map(routeProtocolDirection)
      .filter((direction) => direction != null)
  )
  return (
    <div className='flex min-w-0 flex-wrap items-center gap-1 text-xs wrap-anywhere [&_[data-slot=status-badge]]:h-auto [&_[data-slot=status-badge]]:min-h-5 [&_[data-slot=status-badge]]:px-0 [&_[data-slot=status-badge]>span]:whitespace-normal'>
      {inProgress ? (
        <StatusBadge
          label={t('In progress')}
          variant='neutral'
          size='sm'
          copyable={false}
        />
      ) : (
        <>
          <span className='max-w-full min-w-0' title={t('Request result')}>
            <StatusBadge
              label={t(result ? requestResultLabels[result] : 'Not recorded')}
              variant={
                result === 'success'
                  ? 'success'
                  : result === 'error'
                    ? 'danger'
                    : 'warning'
              }
              size='sm'
              copyable={false}
            />
          </span>
          <span className='max-w-full min-w-0' title={t('Settlement status')}>
            <StatusBadge
              label={t(settlementLabel)}
              variant={settlement === 'pending' ? 'warning' : 'neutral'}
              size='sm'
              copyable={false}
            />
          </span>
        </>
      )}
      {[...directions].map((direction) => (
        <span
          key={direction}
          className='text-muted-foreground min-w-0 whitespace-normal'
        >
          {direction}
        </span>
      ))}
    </div>
  )
}
