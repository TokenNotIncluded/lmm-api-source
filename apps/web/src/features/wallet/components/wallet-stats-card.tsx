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
import { Wallet } from 'lucide-react'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { Skeleton } from '@/components/ui/skeleton'
import { useWalletCurrency } from '@/hooks/use-wallet-currency'
import { toIntlLocale } from '@/i18n/languages'
import { formatCumulativeUserUsage } from '@/lib/cumulative-user-usage'

import {
  nativeCreditDisplay,
  nativeQuotaDisplay,
  walletProjection,
} from '../lib/wallet-projection'
import { walletReferenceValue } from '../lib/wallet-reference'
import type { UserWalletData } from '../types'
import { NativeWalletDetails } from './native-wallet-details'

interface WalletStatsCardProps {
  user: UserWalletData | null
  loading?: boolean
  balanceAction?: ReactNode
  balanceTopup?: ReactNode
}

export function WalletStatsCard(props: WalletStatsCardProps) {
  const { t, i18n } = useTranslation()
  const projection = walletProjection(props.user)
  const financialAvailable = projection.available !== null
  const { currency, config } = useWalletCurrency()
  const reference = walletReferenceValue(
    projection.available,
    currency,
    config,
    toIntlLocale(i18n.resolvedLanguage || i18n.language)
  )
  if (props.loading) {
    return (
      <div className='bg-card flex flex-col gap-5 rounded-2xl p-5 sm:p-6'>
        <Skeleton className='h-5 w-32' />
        <Skeleton className='h-10 w-3/4' />
        <Skeleton className='mt-6 h-5 w-full' />
        <Skeleton className='h-5 w-full' />
      </div>
    )
  }

  const balance = financialAvailable
    ? nativeQuotaDisplay(projection.available, t('Credits'))
    : t('Unavailable')
  const usage = projection.history
    ? formatCumulativeUserUsage(
        props.user,
        (quota) => nativeCreditDisplay(quota, t('Credits'), t('Unknown')),
        t('Credits'),
        i18n.language
      )
    : t('Unavailable')
  const requests = projection.requests?.toLocaleString() ?? t('Unavailable')

  return (
    <section
      id='wallet-balance'
      aria-labelledby='wallet-balance-heading'
      tabIndex={-1}
      className='wallet-summary'
    >
      <div className='wallet-total'>
        <div className='flex flex-wrap items-center justify-between gap-x-3 gap-y-1'>
          <h2
            className='flex min-w-0 items-center gap-2 text-sm font-medium'
            id='wallet-balance-heading'
          >
            <Wallet
              aria-hidden='true'
              className='text-muted-foreground size-4 shrink-0'
            />
            {reference ? t('Reference value') : t('Current Balance')}
          </h2>
          {props.balanceAction}
        </div>
        <p className='wallet-total-value' aria-live='polite' aria-atomic='true'>
          {reference ? `≈ ${reference}` : balance}
        </p>
        {financialAvailable && currency !== 'CREDIT' && (
          <p
            className='text-muted-foreground mt-1.5 text-sm tabular-nums'
            data-wallet-credit-balance
          >
            {reference ? balance : t('Reference value unavailable')}
          </p>
        )}
        {props.balanceTopup}
        <NativeWalletDetails user={props.user} />
      </div>
      <dl className='wallet-usage grid min-w-0 content-center text-sm'>
        {[
          [t('Total Usage'), usage],
          [t('API Requests'), requests],
        ].map(([label, value]) => (
          <div
            key={label}
            className='flex min-w-0 flex-wrap items-baseline justify-between gap-x-4 gap-y-1 py-3'
          >
            <dt className='text-muted-foreground'>{label}</dt>
            <dd className='ms-auto text-end text-base font-semibold tabular-nums'>
              {value}
            </dd>
          </div>
        ))}
      </dl>
    </section>
  )
}
