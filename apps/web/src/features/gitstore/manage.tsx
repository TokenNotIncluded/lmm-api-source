/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { useInfiniteQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { StoreLoading } from '@/features/store/shared'

import { gitStoreApi } from './api'
import { Amount, RequestError } from './shared'
import { GitStoreStock } from './stock'
import type { AuthScope } from './types'

export function GitStoreManage({
  scope,
  active,
}: {
  scope: AuthScope
  active: boolean
}) {
  const { t } = useTranslation()
  const own = useInfiniteQuery({
    queryKey: ['gitstore', scope.userId, scope.sessionId, 'products', 'own'],
    initialPageParam: '',
    queryFn: ({ pageParam }) => gitStoreApi.legacyMerchantProducts(scope, pageParam),
    getNextPageParam: (page) => page.next || undefined,
    enabled: active,
    retry: false,
    refetchOnWindowFocus: false,
  })
  if (!active) return null
  const items = own.data?.pages.flatMap((page) => page.items) ?? []
  return (
    <section className='space-y-5' aria-labelledby='gitstore-products-heading'>
      <h2 id='gitstore-products-heading' className='text-lg font-semibold'>
        {t('My products')}
      </h2>
      <RequestError error={own.error} />
      {own.error && (
        <Button variant='outline' onClick={() => void own.refetch()}>
          {t('Retry')}
        </Button>
      )}
      {own.isPending ? (
        <StoreLoading />
      ) : (
        <div className='space-y-4'>
          {own.isSuccess && items.length === 0 && (
            <p className='text-muted-foreground text-sm'>
              {t('No products yet.')}
            </p>
          )}
          {items.map((product) => (
            <article
              key={product.id}
              className='bg-card min-w-0 space-y-4 rounded-2xl p-4'
            >
              <div className='flex flex-wrap items-center justify-between gap-2'>
                <h3 className='font-medium break-words'>{product.title}</h3>
                <Amount value={product.price} />
              </div>
              {/* Existing vouchers must still be fulfillable when stock runs out. */}
              {product.available >= 0 && (
                <GitStoreStock scope={scope} productId={product.id} />
              )}
            </article>
          ))}
        </div>
      )}
      {own.hasNextPage && (
        <Button
          variant='outline'
          disabled={own.isFetchingNextPage}
          onClick={() => void own.fetchNextPage()}
        >
          {t('Load more')}
        </Button>
      )}
    </section>
  )
}
