/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { ArrowLeft, History, WalletCards } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { refreshCurrentAccount } from '@/features/onboarding/use-auth-user-refresh'
import { NativeWalletCheckout } from '@/features/wallet/components/native-wallet-checkout'
import {
  nativeCreditDisplay,
  walletProjection,
} from '@/features/wallet/lib/wallet-projection'
import { useSystemConfig } from '@/hooks/use-system-config'
import { useAuthStore } from '@/stores/auth-store'

import type { StoreCatalogueProduct } from './catalogue-types'
import { StoreCollectionActions } from './collection-actions'
import { StoreAuthGate, StoreBadges } from './shared'
import { useWalletProductCopy } from './wallet-product'

import '@/features/wallet/wallet-layout.css'

export function StoreWalletProduct({
  product,
}: {
  product?: StoreCatalogueProduct
}) {
  const { t } = useTranslation()
  const copy = useWalletProductCopy()
  const user = useAuthStore((state) => state.auth.user)
  const balance = walletProjection(user).available
  useSystemConfig({ autoLoad: !!user })
  return (
    <div className='mx-auto w-full max-w-5xl space-y-5 pb-10 sm:space-y-8'>
      <div className='flex items-center justify-between gap-2'>
        <a
          className='text-muted-foreground hover:text-foreground inline-flex min-h-11 items-center gap-2 text-sm hover:underline'
          href='/store'
        >
          <ArrowLeft className='size-4 rtl:rotate-180' aria-hidden='true' />
          {t('Back to store')}
        </a>
        <div data-feedback-slot='' className='flex shrink-0' />
      </div>
      <div className='grid items-start gap-6 md:grid-cols-[minmax(0,1fr)_minmax(22rem,1.15fr)] md:grid-rows-[auto_1fr] md:gap-x-10 lg:gap-x-16'>
        <section className='min-w-0 space-y-5 md:pt-3'>
          <div className='flex items-center gap-3'>
            <span className='bg-primary/10 text-primary grid size-11 place-items-center rounded-2xl'>
              <WalletCards
                aria-hidden='true'
                className='size-6'
                strokeWidth={1.6}
              />
            </span>
            {product && <StoreBadges product={product} />}
          </div>
          <div className='space-y-2'>
            <h1 className='console-page-title text-3xl font-semibold tracking-tight'>
              {copy.title}
            </h1>
            <p className='text-muted-foreground max-w-prose text-sm leading-6'>
              {copy.description}
            </p>
          </div>
          {user && (
            <div className='flex flex-wrap items-center justify-between gap-2'>
              <div className='min-w-0 space-y-1'>
                <p className='text-muted-foreground text-sm [overflow-wrap:anywhere]'>
                  {t('Current Balance')} · {user.username}
                </p>
                <p className='text-xl font-medium tracking-tight tabular-nums'>
                  {nativeCreditDisplay(balance, t('Credits'), t('Unavailable'))}
                </p>
              </div>
              {product && (
                <Button
                  variant='ghost'
                  size='sm'
                  render={<a href='/wallet?show_history=true' />}
                >
                  <History aria-hidden='true' />
                  {t('Order History')}
                </Button>
              )}
            </div>
          )}
        </section>
        <div className='min-w-0 md:col-start-2 md:row-span-2 md:row-start-1'>
          <StoreAuthGate>
            {balance === null ? (
              <div className='bg-muted/50 space-y-4 rounded-2xl p-5'>
                <p
                  role='status'
                  className='text-muted-foreground text-sm leading-6'
                >
                  {t(
                    'Wallet data is unavailable. Payments and transfers are disabled until it is restored.'
                  )}
                </p>
                <Button
                  variant='outline'
                  onClick={() => void refreshCurrentAccount()}
                >
                  {t('Refresh account status')}
                </Button>
              </div>
            ) : (
              <NativeWalletCheckout
                onUpdated={() => void refreshCurrentAccount()}
              />
            )}
          </StoreAuthGate>
        </div>
        {product && <StoreCollectionActions product={product} />}
      </div>
    </div>
  )
}
