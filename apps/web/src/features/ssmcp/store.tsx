/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { useParams, useSearch } from '@tanstack/react-router'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { refreshCurrentAccount } from '@/features/onboarding/use-auth-user-refresh'
import { catalogueApi } from '@/features/store/catalogue-api'
import { StoreClaimPage } from '@/features/store/claim-page'
import { StoreOrdersPage } from '@/features/store/orders-page'
import { StoreCheckout } from '@/features/store/product-page'
import { StoreError, StoreLoading } from '@/features/store/shared'
import { useStoreViewer } from '@/features/store/store-viewer'
import { StoreProductPrice } from '@/features/store/variant-summary'
import {
  isWalletProduct,
  useWalletProductCopy,
  WALLET_PRODUCT_ID,
} from '@/features/store/wallet-product'
import { StoreWalletProduct } from '@/features/store/wallet-product-page'
import { WalletOrderStatus } from '@/features/wallet/components/native-wallet-checkout'

import { RelayCatalogue } from './relay-catalogue'
import { RelayHome } from './relay-home'

export function RelayStore() {
  return (
    <RelayHome>
      <RelayCatalogue />
    </RelayHome>
  )
}

export function RelayStoreProduct() {
  const { productId = '' } = useParams({ strict: false }) as {
    productId?: string
  }
  const { variant_id, quantity = 1 } = useSearch({ strict: false }) as {
    variant_id?: string
    quantity?: number
  }
  const viewer = useStoreViewer()
  const { t } = useTranslation()
  const wallet = useWalletProductCopy()
  const valid = /^[a-zA-Z0-9-]{1,64}$/.test(productId)
  const product = useQuery({
    queryKey: ['store', 'relay-product', viewer, productId],
    queryFn: ({ signal }) => catalogueApi.product(productId, signal),
    enabled: valid,
    gcTime: 0,
    refetchOnMount: 'always',
    refetchInterval: 60000,
    retry: false,
  })
  const item = product.isError ? undefined : product.data
  return (
    <RelayHome>
      <div className='mx-auto max-w-3xl space-y-7'>
        {!(
          viewer !== 'anonymous' &&
          item?.id === productId &&
          isWalletProduct(item)
        ) && (
          <a
            className='text-muted-foreground hover:text-foreground inline-flex min-h-11 items-center text-sm'
            href='/store'
          >
            ← {t('View products')}
          </a>
        )}
        {!valid ? (
          <StoreError error={new Error('Product not found')} />
        ) : product.isPending ? (
          <StoreLoading />
        ) : item && item.id === productId ? (
          viewer === 'anonymous' ? (
            <section className='space-y-5'>
              <h1 className='text-2xl font-semibold tracking-tight [overflow-wrap:anywhere]'>
                {isWalletProduct(item) ? wallet.title : item.title}
              </h1>
              <p className='text-muted-foreground max-w-prose text-sm leading-relaxed [overflow-wrap:anywhere] whitespace-pre-wrap'>
                {isWalletProduct(item) ? wallet.description : item.description}
              </p>
              <StoreProductPrice product={item} />
              <div>
                <Button
                  render={
                    <a
                      href={`/sign-in?redirect=${encodeURIComponent(location.pathname + location.search)}`}
                    />
                  }
                >
                  {t('Sign in to buy')}
                </Button>
              </div>
            </section>
          ) : isWalletProduct(item) ? (
            <StoreWalletProduct />
          ) : (
            <section className='space-y-6'>
              <h1 className='text-2xl font-semibold tracking-tight [overflow-wrap:anywhere]'>
                {item.title}
              </h1>
              <StoreCheckout
                key={JSON.stringify([productId, viewer, variant_id, quantity])}
                product={item}
                initialVariantId={variant_id}
                initialQuantity={quantity}
              />
            </section>
          )
        ) : (
          <>
            {productId === WALLET_PRODUCT_ID && viewer !== 'anonymous' && (
              <WalletOrderStatus
                onUpdated={() => void refreshCurrentAccount()}
              />
            )}
            <StoreError
              error={product.error || new Error('Product not found')}
              retry={() => void product.refetch()}
            />
          </>
        )}
      </div>
    </RelayHome>
  )
}

export function RelayStoreOrders() {
  return (
    <RelayHome>
      <div className='mx-auto max-w-3xl space-y-5'>
        <WalletOrderStatus onUpdated={() => void refreshCurrentAccount()} />
        <StoreOrdersPage />
      </div>
    </RelayHome>
  )
}

export function RelayStoreClaim() {
  const { t } = useTranslation()
  const { token } = useParams({ strict: false }) as { token: string }
  return (
    <main className='mx-auto max-w-2xl space-y-6 px-5 py-8'>
      <a
        href='/store/orders'
        rel='noreferrer'
        className='text-muted-foreground hover:text-foreground text-sm'
      >
        ← {t('Order history')}
      </a>
      <StoreClaimPage token={token} />
    </main>
  )
}
