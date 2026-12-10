/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { ArrowUpRight, ChevronDown } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { catalogueApi } from '@/features/store/catalogue-api'
import { StoreError, StoreLoading } from '@/features/store/shared'
import { useStoreViewer } from '@/features/store/store-viewer'
import { StoreProductPrice } from '@/features/store/variant-summary'
import {
  isWalletProduct,
  useWalletProductCopy,
} from '@/features/store/wallet-product'

// Preview and deployed storefront deliberately use the same restricted endpoint.
// The preview expands rows in place so it never navigates to the global store.
export function RelayCatalogue({
  preview = false,
  embedded = false,
}: {
  preview?: boolean
  embedded?: boolean
}) {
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
        {!preview && viewer !== 'anonymous' && (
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
            const summary = (
              <>
                <span className='min-w-0 flex-1 font-medium [overflow-wrap:anywhere]'>
                  {topup ? wallet.title : product.title}
                </span>
                <span className='text-muted-foreground text-sm tabular-nums'>
                  <StoreProductPrice product={product} />
                </span>
              </>
            )
            const row =
              'group hover:text-primary flex cursor-pointer flex-wrap items-center gap-3 py-5 transition-colors'
            return preview ? (
              <details key={product.id} className='group'>
                <summary className={row}>
                  {summary}
                  <ChevronDown
                    className='size-4 transition-transform group-open:rotate-180'
                    aria-hidden
                  />
                </summary>
                <p className='text-muted-foreground max-w-prose pb-5 text-sm leading-relaxed [overflow-wrap:anywhere] whitespace-pre-wrap'>
                  {topup
                    ? wallet.description
                    : product.description || product.title}
                </p>
              </details>
            ) : (
              <a
                key={product.id}
                href={`/store/products/${encodeURIComponent(product.id)}`}
                className={row}
              >
                {summary}
                <ArrowUpRight
                  aria-hidden
                  className='size-4 transition-transform group-hover:translate-x-0.5 rtl:-scale-x-100'
                />
              </a>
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
