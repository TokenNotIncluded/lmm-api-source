/*
Copyright (C) 2026 LIghtJUNction
SPDX-License-Identifier: AGPL-3.0-or-later
*/
import type { UseQueryResult } from '@tanstack/react-query'

import { Button } from '@/components/ui/button'

import type { CallResponse, Income, MarketCall } from './api'
import { marketStatus } from './copy'
import { useMarketTranslation as useTranslation } from './provider-i18n'
import { MarketStatusIcon } from './status-icon'
import { CallResult } from './tool-actions'
import { ReportCallButton } from './reports'
import { usageQuantityLabel, usageSourceLabel } from './usage-pricing'

const PAGE_SIZE = 30

function Pager({
  offset,
  count,
  pending,
  onOffset,
}: {
  offset: number
  count: number | undefined
  pending: boolean
  onOffset: (offset: number) => void
}) {
  const { t } = useTranslation()
  return (
    <div className='flex justify-end gap-2'>
      <Button
        variant='outline'
        disabled={offset === 0 || pending}
        onClick={() => onOffset(Math.max(0, offset - PAGE_SIZE))}
      >
        {t('Previous')}
      </Button>
      <Button
        variant='outline'
        disabled={count !== PAGE_SIZE || pending}
        onClick={() => onOffset(offset + PAGE_SIZE)}
      >
        {t('Next')}
      </Button>
    </div>
  )
}

export function MarketRecords({
  calls,
  income,
  callsOffset,
  incomeOffset,
  onCallsOffset,
  onIncomeOffset,
  record,
  formatQuota,
  onViewResult,
}: {
  calls: UseQueryResult<MarketCall[]>
  income: UseQueryResult<Income[]>
  callsOffset: number
  incomeOffset: number
  onCallsOffset: (offset: number) => void
  onIncomeOffset: (offset: number) => void
  record: CallResponse | null
  formatQuota: (quota: number) => string
  onViewResult: (callID: string) => void
}) {
  const { t } = useTranslation()
  return (
    <>
      {(calls.isPending || income.isPending) && (
        <p role='status' className='text-muted-foreground'>
          {t('Loading…')}
        </p>
      )}
      {(calls.isError || income.isError) && (
        <div role='alert' className='space-y-2'>
          <p>{t('Could not load records.')}</p>
          <Button
            variant='outline'
            onClick={() =>
              void Promise.allSettled([calls.refetch(), income.refetch()])
            }
          >
            {t('Retry')}
          </Button>
        </div>
      )}
      <h3 className='font-semibold'>{t('Recent calls')}</h3>
      {calls.isSuccess && calls.data.length === 0 && (
        <p className='text-muted-foreground'>{t('No calls yet')}</p>
      )}
      {calls.data?.map((item) => (
        <div
          key={item.id}
          className='flex flex-wrap items-center justify-between gap-3 border-b py-3 text-sm'
        >
          <div className='min-w-0'>
            <p>
              {new Date(item.created_at * 1000).toLocaleString()} ·{' '}
              {item.client_id}
            </p>
            <p className='text-muted-foreground break-all'>{item.id}</p>
            <p className='flex flex-wrap items-center gap-1 tabular-nums'>
              <MarketStatusIcon value={item.execution_status} />
              {marketStatus(item.execution_status, t)} /{' '}
              {marketStatus(item.settlement_status, t)} ·{' '}
              {['held', 'reserved'].includes(item.settlement_status)
                ? t('Reserved')
                : t('Amount')}
              :{' '}
              {item.price_quota === undefined
                ? t('Unknown')
                : formatQuota(
                    item.settlement_status === 'released' ? 0 : item.price_quota
                  )}
            </p>
            {item.usage_quantities && (
              <p className='text-muted-foreground'>
                {t(usageSourceLabel(item.usage_source))}:{' '}
                {usageQuantityLabel(item.usage_quantities, t)}
              </p>
            )}
          </div>
          <Button variant='outline' onClick={() => onViewResult(item.id)}>
            {t('View result')}
          </Button>
          {['settled', 'released'].includes(item.settlement_status) && (
            <ReportCallButton callID={item.id} />
          )}
        </div>
      ))}
      <Pager
        offset={callsOffset}
        count={calls.data?.length}
        pending={calls.isPending}
        onOffset={onCallsOffset}
      />
      {record && <CallResult response={record} />}
      <h3 className='font-semibold'>{t('Income transfers')}</h3>
      {income.data?.length === 0 && (
        <p className='text-muted-foreground'>{t('No income transfers yet')}</p>
      )}
      {income.data?.map((item) => (
        <div
          key={item.id}
          className='flex flex-wrap justify-between gap-2 border-b py-3 text-sm'
        >
          <span className='text-muted-foreground break-all'>
            {item.call_id}
          </span>
          <span className='tabular-nums'>+{formatQuota(item.quota)}</span>
        </div>
      ))}
      <Pager
        offset={incomeOffset}
        count={income.data?.length}
        pending={income.isPending}
        onOffset={onIncomeOffset}
      />
    </>
  )
}
