/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { useParams, useSearch } from '@tanstack/react-router'
import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { refreshCurrentAccount } from '@/features/onboarding/use-auth-user-refresh'
import { catalogueApi } from '@/features/store/catalogue-api'
import { StoreOrdersPage } from '@/features/store/orders-page'
import { StoreCheckout } from '@/features/store/product-page'
import { StoreError, StoreLoading } from '@/features/store/shared'
import { useStoreViewer } from '@/features/store/store-viewer'
import { NativeWalletCheckout } from '@/features/wallet/components/native-wallet-checkout'

import { RelayHome } from './relay-home'

function TrafficStoreLayout({ children }: { children: ReactNode }) {
  const { t } = useTranslation()
  return (
    <RelayHome
      headerAction={
        <Button variant='ghost' render={<a href='/store' />}>
          {t('Relay traffic')}
        </Button>
      }
    >
      <div className='mx-auto max-w-3xl space-y-8'>
        <nav aria-label={t('Store')} className='flex flex-wrap gap-2'>
          <Button variant='outline' render={<a href='/store' />}>
            {t('View products')}
          </Button>
          <Button variant='outline' render={<a href='/store/orders' />}>
            {t('Order history')}
          </Button>
          <Button variant='outline' render={<a href='/store/payment' />}>
            {t('Top up')}
          </Button>
        </nav>
        {children}
      </div>
    </RelayHome>
  )
}

export function RelayStore() {
  const { t } = useTranslation()
  const viewer = useStoreViewer()
  const [page, setPage] = useState(1)
  const products = useQuery({
    queryKey: ['store', 'relay-catalogue', viewer, page],
    queryFn: ({ signal }) => catalogueApi.relayProducts(page, signal),
    retry: false,
  })
  return (
    <TrafficStoreLayout>
      <h1 className='text-2xl font-semibold tracking-tight'>
        {t('Relay traffic')}
      </h1>
      <StoreError
        error={products.error}
        retry={() => void products.refetch()}
      />
      {products.isPending ? (
        <StoreLoading />
      ) : (
        products.data && (
          <>
            <div className='divide-y'>
              {products.data.items.length === 0 && (
                <p className='text-muted-foreground py-8'>
                  {t('No products found')}
                </p>
              )}
              {products.data.items.map((product) => (
                <article
                  key={product.id}
                  className='flex flex-wrap items-center justify-between gap-4 py-6'
                >
                  <h2 className='min-w-0 text-lg font-medium break-words'>
                    {product.title}
                  </h2>
                  <Button
                    render={
                      <a
                        href={`/store/products/${encodeURIComponent(product.id)}`}
                      />
                    }
                  >
                    {t('Buy now')}
                  </Button>
                </article>
              ))}
            </div>
            {(page > 1 || products.data.has_more) && (
              <div className='flex justify-end gap-2'>
                <Button
                  variant='outline'
                  disabled={page === 1 || products.isFetching}
                  onClick={() => setPage((value) => value - 1)}
                >
                  {t('Previous page')}
                </Button>
                <Button
                  variant='outline'
                  disabled={!products.data.has_more || products.isFetching}
                  onClick={() => setPage((value) => value + 1)}
                >
                  {t('Next page')}
                </Button>
              </div>
            )}
          </>
        )
      )}
    </TrafficStoreLayout>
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
  const valid = /^[a-zA-Z0-9-]{1,64}$/.test(productId)
  const product = useQuery({
    queryKey: ['store', 'product', viewer, productId],
    queryFn: ({ signal }) => catalogueApi.product(productId, signal),
    enabled: valid,
    retry: false,
  })
  return (
    <TrafficStoreLayout>
      {!valid ? (
        <StoreError error={new Error('Product not found')} />
      ) : product.isPending ? (
        <StoreLoading />
      ) : product.data ? (
        <section className='space-y-6'>
          <h1 className='text-2xl font-semibold tracking-tight'>
            {product.data.title}
          </h1>
          <StoreCheckout
            key={JSON.stringify([productId, viewer, variant_id, quantity])}
            product={product.data}
            initialVariantId={variant_id}
            initialQuantity={quantity}
          />
        </section>
      ) : (
        <StoreError
          error={product.error || new Error('Product not found')}
          retry={() => void product.refetch()}
        />
      )}
    </TrafficStoreLayout>
  )
}

export function RelayStoreOrders() {
  return (
    <TrafficStoreLayout>
      <StoreOrdersPage />
    </TrafficStoreLayout>
  )
}

export function RelayStorePayment() {
  return (
    <TrafficStoreLayout>
      <NativeWalletCheckout onUpdated={() => void refreshCurrentAccount()} />
    </TrafficStoreLayout>
  )
}
