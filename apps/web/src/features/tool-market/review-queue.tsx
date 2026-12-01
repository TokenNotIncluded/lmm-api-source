/*
Copyright (C) 2026 LIghtJUNction
SPDX-License-Identifier: AGPL-3.0-or-later
*/
import type { UseQueryResult } from '@tanstack/react-query'
import { XCircle } from 'lucide-react'

import { Button } from '@/components/ui/button'

import type { MarketConfig, MarketService } from './api'
import { MarketSettings } from './market-settings'
import { useMarketTranslation as useTranslation } from './provider-i18n'
import { MarketReports } from './reports'

export function MarketReviewQueue({
  reviews,
  config,
  canConfigure,
  deleteSupported,
  deleting,
  onReview,
  onDelete,
}: {
  reviews: UseQueryResult<MarketService[]>
  config: MarketConfig | undefined
  canConfigure: boolean
  deleteSupported: boolean
  deleting: boolean
  onReview: (id: string) => void
  onDelete: (service: MarketService) => void
}) {
  const { t } = useTranslation()
  return (
    <>
      {reviews.isError && (
        <div
          role='alert'
          className='flex flex-wrap items-center gap-2 text-sm'
        >
          <XCircle aria-hidden='true' className='text-destructive size-4' />
          <p>{t('Could not load tools.')}</p>
          <Button variant='outline' onClick={() => void reviews.refetch()}>
            {t('Retry')}
          </Button>
        </div>
      )}
      {reviews.data?.length === 0 && (
        <p className='text-muted-foreground'>{t('No pending reviews')}</p>
      )}
      {reviews.data?.map((item) => (
        <div
          key={item.id}
          className='flex flex-wrap items-center justify-between gap-3 border-b py-4'
        >
          <span className='text-sm break-all'>
            {item.id} ·{' '}
            {t('Provider account {{id}}', { id: item.owner_id })}
          </span>
          <div className='flex flex-wrap gap-2'>
            <Button variant='outline' onClick={() => onReview(item.id)}>
              {t('Review')}
            </Button>
            {deleteSupported && (
              <Button
                variant='outline'
                disabled={deleting}
                onClick={() => onDelete(item)}
              >
                {t('Delete')}
              </Button>
            )}
          </div>
        </div>
      ))}
      <MarketReports />
      {canConfigure && config && (
        <MarketSettings
          key={`${config.enabled}:${config.fee_bps}:${config.recipient_id}`}
          config={config}
        />
      )}
    </>
  )
}
