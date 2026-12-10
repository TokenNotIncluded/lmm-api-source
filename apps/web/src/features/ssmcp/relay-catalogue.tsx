/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { ArrowUpRight } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button, buttonVariants } from '@/components/ui/button'
import { catalogueApi } from '@/features/store/catalogue-api'
import { StoreError, StoreLoading } from '@/features/store/shared'
import { useStoreViewer } from '@/features/store/store-viewer'
import { StoreProductPrice } from '@/features/store/variant-summary'
import {
  isWalletProduct,
  useWalletProductCopy,
} from '@/features/store/wallet-product'

// Both entry points list only relay products. The active edition owns checkout.
export function RelayCatalogue({ embedded = false }: { embedded?: boolean }) {
  const { t } = useTranslation()
  const wallet = useWalletProductCopy()
  const [page, setPage] = useState(1)
  const viewer = useStoreViewer()
  const products = useQuery({
    queryKey: ['store', 'relay-catalogue', viewer, page],
    queryFn: ({ signal }) => catalogueApi.relayProducts(page, signal),
    retry: false,
    gcTime: 0,
    refetchOnMount: 'always',
    refetchInterval: 60000,
  })
  const Heading = embedded ? 'h2' : 'h1'
  const items = products.data?.items ?? []
  return (
    <section
      id='mainland-store'
      aria-labelledby='mainland-title'
      className='scroll-mt-6'
    >
      <div className='flex flex-wrap items-center justify-between gap-3 pb-3'>
        <Heading
          id='mainland-title'
          className={
            embedded
              ? 'text-xl font-semibold tracking-tight'
              : 'text-3xl font-semibold tracking-tight'
          }
        >
          {t('Store')}
        </Heading>
        {viewer !== 'anonymous' && (
          <a
            href='/store/orders'
            className='text-muted-foreground hover:text-foreground inline-flex items-center gap-1.5 py-2 text-sm'
          >
            {t('Order history')}
            <ArrowUpRight aria-hidden className='size-4' />
          </a>
        )}
      </div>
      {products.isError ? (
        <StoreError
          error={products.error}
          retry={() => void products.refetch()}
        />
      ) : products.isPending ? (
        <StoreLoading />
      ) : (
        <div className='divide-border/60 border-border/60 divide-y border-t'>
          {!items.length && (
            <p className='text-muted-foreground py-6 text-sm' role='status'>
              {t('No products are listed yet.')}
            </p>
          )}
          {items.map((product) => {
            const topup = isWalletProduct(product)
            const title = topup ? wallet.title : product.title
            const description = topup ? wallet.description : product.description
            const target = `/store/products/${encodeURIComponent(product.id)}`
            const signIn = viewer === 'anonymous'
            const balanceOnly =
              !topup &&
              product.payment_methods?.length === 1 &&
              product.payment_methods[0] === 'balance'
            return (
              <article key={product.id} className='space-y-2 py-5'>
                <div className='flex flex-wrap items-center justify-between gap-x-4 gap-y-3'>
                  <div className='min-w-0 flex-1 basis-36 space-y-1'>
                    <h3 className='font-medium [overflow-wrap:anywhere]'>
                      {title}
                    </h3>
                    {!topup && (
                      <div className='text-muted-foreground flex flex-wrap gap-x-3 text-sm tabular-nums'>
                        <StoreProductPrice product={product} />
                        {balanceOnly && <span>{t('Pay with balance')}</span>}
                      </div>
                    )}
                  </div>
                  <a
                    className={buttonVariants({
                      size: 'lg',
                      className: 'max-w-full rounded-full whitespace-normal',
                    })}
                    href={
                      signIn
                        ? `/sign-in?redirect=${encodeURIComponent(target)}`
                        : target
                    }
                  >
                    {signIn
                      ? t('Sign in to buy')
                      : topup
                        ? wallet.amount
                        : t('Buy now')}
                    <span className='sr-only'> {title}</span>
                    <ArrowUpRight aria-hidden className='size-4' />
                  </a>
                </div>
                {description && description !== title && (
                  <p className='text-muted-foreground max-w-prose text-sm leading-relaxed [overflow-wrap:anywhere] whitespace-pre-wrap'>
                    {description}
                  </p>
                )}
              </article>
            )
          })}
        </div>
      )}
      {(page > 1 || (!products.isError && products.data?.has_more)) && (
        <div className='mt-3 flex justify-end gap-2'>
          <Button
            size='sm'
            variant='ghost'
            disabled={page === 1 || products.isFetching}
            onClick={() => setPage(page - 1)}
          >
            {t('Previous page')}
          </Button>
          <Button
            size='sm'
            variant='ghost'
            disabled={
              products.isError ||
              !products.data?.has_more ||
              products.isFetching
            }
            onClick={() => setPage(page + 1)}
          >
            {t('Next page')}
          </Button>
        </div>
      )}
    </section>
  )
}
