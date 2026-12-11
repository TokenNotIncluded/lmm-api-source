/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.
*/

import { Link } from '@tanstack/react-router'
import { CircleHelp } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from '@/components/ui/tooltip'
import { cn } from '@/lib/utils'

import { useAccountBalance } from './use-account-balance'

/** The balance and wallet link stay visible at compact viewport widths. */
export function AccountBalanceBadge({
  className,
  compactMobile = false,
}: {
  className?: string
  compactMobile?: boolean
}) {
  const { t } = useTranslation()
  const {
    balance,
    balanceLabel,
    currency,
    description,
    reference,
    visibleBalance,
    walletAction,
  } = useAccountBalance()

  return (
    <>
      {compactMobile && (
        <Link
          to='/wallet'
          className='bg-card hover:bg-accent focus-visible:ring-ring/50 inline-flex h-auto min-h-11 max-w-32 min-w-11 shrink-0 items-center justify-center gap-1 rounded-xl px-2 py-1 text-sm font-medium tabular-nums outline-none focus-visible:ring-[3px] max-[365px]:max-w-24 md:hidden'
          aria-label={`${description} · ${walletAction}`}
          title={`${description} · ${walletAction}`}
          data-testid='mobile-account-balance'
        >
          <span className='min-w-0 text-center leading-4 wrap-anywhere whitespace-normal'>
            {reference && (
              <span className='block text-[10px] font-normal'>
                {balanceLabel}
              </span>
            )}
            {visibleBalance}
          </span>
        </Link>
      )}
      <div
        className={cn(
          'bg-card inline-flex h-11 min-w-0 shrink-0 items-center rounded-xl text-xs font-medium md:h-9',
          compactMobile && 'hidden md:inline-flex',
          className
        )}
        data-testid='account-balance-badge'
      >
        <span className='text-muted-foreground ps-2 md:ps-2.5'>
          {balanceLabel}
        </span>
        <Tooltip>
          <TooltipTrigger
            render={
              <button
                type='button'
                className='text-muted-foreground hover:text-foreground focus-visible:ring-ring/50 inline-flex size-7 items-center justify-center rounded-full text-[10px] font-semibold outline-none focus-visible:ring-[3px]'
                aria-label={t('Wallet balance')}
              />
            }
          >
            <CircleHelp className='size-3.5' aria-hidden='true' />
          </TooltipTrigger>
          <TooltipContent side='bottom' className='max-w-72 leading-5'>
            {reference ? (
              <>
                {t('Balance')}: {balance}
                <br />
                {t(
                  'Reference values use the current pricing rate. Your balance is recorded in credits.'
                )}
              </>
            ) : currency === 'CREDIT' ? (
              description
            ) : (
              t('Reference value unavailable')
            )}
          </TooltipContent>
        </Tooltip>
        <Link
          to='/wallet'
          className='hover:text-accent-foreground focus-visible:ring-ring/50 max-w-44 truncate px-2 tabular-nums outline-none focus-visible:ring-[3px]'
          aria-label={description}
        >
          {visibleBalance}
        </Link>
        <Link
          to='/wallet'
          className='text-primary hover:bg-accent hover:text-accent-foreground focus-visible:ring-ring/50 inline-flex h-full shrink-0 items-center rounded-e-xl px-2 font-semibold outline-none focus-visible:ring-[3px] md:px-2.5'
          aria-label={walletAction}
        >
          {walletAction}
        </Link>
      </div>
    </>
  )
}
