/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { ChevronDown } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from '@/components/ui/collapsible'
import { Input } from '@/components/ui/input'

import {
  MAINLAND_PRODUCT_LIMIT,
  storeApi,
  StoreAPIError,
  type MainlandProductSelection,
} from './api'
import { StoreError, StoreLoading } from './shared'
import type { StoreProduct } from './types'
import { isWalletProduct, useWalletProductCopy } from './wallet-product'

function candidate(p: StoreProduct, userId: number) {
  if (p.visibility !== 'public' || p.status !== 'published' || p.test_mode) {
    return false
  }
  if (isWalletProduct(p)) return true
  // A seller can see their own item as paused when self-purchase is disabled.
  // The server checks actual buyer availability when adding the item.
  return (
    p.record_kind !== 'native' &&
    (p.seller_id === userId ||
      (!p.trading_paused && p.payment_methods?.length > 0))
  )
}

export function MainlandProducts({ userId }: { userId: number }) {
  const { t } = useTranslation()
  const wallet = useWalletProductCopy()
  const client = useQueryClient()
  const [open, setOpen] = useState(false)
  const [input, setInput] = useState('')
  const [search, setSearch] = useState('')
  const [page, setPage] = useState(1)
  const [draft, setDraft] = useState<MainlandProductSelection | null>(null)
  const [error, setError] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  const [saved, setSaved] = useState(false)
  const key = ['store', 'mainland-products', userId]
  const policy = useQuery({
    queryKey: key,
    queryFn: storeApi.mainlandProducts,
    enabled: open,
    gcTime: 0,
    staleTime: Infinity,
    retry: false,
  })
  const products = useQuery({
    queryKey: ['store', 'mainland-candidates', userId, search, page],
    queryFn: () => storeApi.products(search, page),
    enabled: open && !!policy.data,
    retry: false,
  })
  const items = products.data?.items.filter((p) => candidate(p, userId)) ?? []
  const current = draft ?? policy.data
  const ids = current?.product_ids ?? []
  const selected = new Set(ids)
  const conflict =
    (error instanceof StoreAPIError && error.status === 409) ||
    (draft !== null && draft.revision !== policy.data?.revision)
  const locked = busy || policy.isFetching || policy.isError || conflict

  function toggle(id: string, checked: boolean) {
    if (
      locked ||
      !current ||
      !policy.data ||
      (checked && ids.length >= MAINLAND_PRODUCT_LIMIT)
    ) {
      return
    }
    const next = checked ? [...ids, id] : ids.filter((value) => value !== id)
    const original = policy.data.product_ids
    setDraft(
      next.length === original.length &&
        next.every((value) => original.includes(value))
        ? null
        : { revision: current.revision, product_ids: next }
    )
    setSaved(false)
    setError(null)
  }
  async function reload() {
    const fresh = await policy.refetch()
    if (fresh.isSuccess) {
      setDraft(null)
      setError(null)
      setSaved(false)
      void products.refetch()
    }
  }
  async function save() {
    if (locked || !draft) return
    setBusy(true)
    setError(null)
    try {
      const result = await storeApi.saveMainlandProducts(draft)
      client.setQueryData(key, result)
      setDraft(null)
      setSaved(true)
    } catch (issue) {
      setError(issue)
    } finally {
      setBusy(false)
    }
  }

  return (
    <Collapsible
      open={open}
      onOpenChange={setOpen}
      className='border-b pb-2 text-sm'
    >
      <CollapsibleTrigger className='group flex min-h-11 w-full items-center justify-between gap-3 text-left font-medium'>
        {t('Mainland store allowlist')}
        {draft && (
          <span className='text-muted-foreground ms-auto text-xs'>
            {t('Unsaved changes')}
          </span>
        )}
        <ChevronDown
          aria-hidden
          className='size-4 shrink-0 group-aria-expanded:rotate-180'
        />
      </CollapsibleTrigger>
      <CollapsibleContent className='space-y-3 pb-3'>
        <StoreError error={policy.error} retry={() => void reload()} />
        {policy.isPending && <StoreLoading />}
        {current && (
          <>
            <p className='text-muted-foreground text-sm'>
              {t(
                'Only products you select and save appear in the mainland store. Leave all unchecked to show none.'
              )}
            </p>
            <form
              className='flex max-w-xl gap-2'
              onSubmit={(event) => {
                event.preventDefault()
                setSearch(input.trim())
                setPage(1)
              }}
            >
              <Input
                type='search'
                aria-label={t('Search products')}
                placeholder={t('Search products')}
                value={input}
                onChange={(event) => setInput(event.target.value)}
              />
              <Button type='submit' variant='outline'>
                {t('Search')}
              </Button>
            </form>
            {conflict ? (
              <div
                role='alert'
                className='text-destructive flex flex-wrap items-center gap-2'
              >
                {t('Configuration changed. Reload before saving.')}
                <Button
                  disabled={policy.isFetching}
                  variant='outline'
                  onClick={() => void reload()}
                >
                  {t('Reload')}
                </Button>
              </div>
            ) : (
              <StoreError error={error} />
            )}
            <div className='flex flex-wrap items-start justify-between gap-x-3 gap-y-2'>
              <details className='min-w-0 flex-1'>
                <summary className='cursor-pointer py-2 font-medium tabular-nums'>
                  {t('Selected')} {ids.length} / {MAINLAND_PRODUCT_LIMIT}
                </summary>
                {ids.map((id) => (
                  <div key={id} className='flex flex-wrap items-center gap-x-2'>
                    <code className='text-muted-foreground text-xs [overflow-wrap:anywhere]'>
                      {id}
                    </code>
                    <Button
                      variant='ghost'
                      size='sm'
                      disabled={locked}
                      aria-label={t('Remove {{value}}', { value: id })}
                      onClick={() => toggle(id, false)}
                    >
                      {t('Remove')}
                    </Button>
                  </div>
                ))}
              </details>
              <div className='flex flex-wrap items-center gap-2'>
                {saved && (
                  <span role='status' className='text-muted-foreground'>
                    {t('Saved')}
                  </span>
                )}
                <Button disabled={locked || !draft} onClick={() => void save()}>
                  {busy ? t('Saving...') : t('Save changes')}
                </Button>
              </div>
            </div>
            <StoreError
              error={products.error}
              retry={() => void products.refetch()}
            />
            {products.isPending && <StoreLoading />}
            {products.isSuccess && items.length === 0 && (
              <p className='text-muted-foreground'>{t('No products found')}</p>
            )}
            <div className='max-h-[48svh] divide-y overflow-y-auto'>
              {items.map((product) => {
                const checked = selected.has(product.id)
                const disabled =
                  locked || (!checked && ids.length >= MAINLAND_PRODUCT_LIMIT)
                return (
                  <label
                    key={product.id}
                    className='hover:bg-muted/50 flex min-h-12 cursor-pointer items-center gap-3 px-2 py-2 has-disabled:cursor-default has-disabled:opacity-60'
                  >
                    <input
                      type='checkbox'
                      className='accent-primary focus-visible:ring-ring size-4 shrink-0 focus-visible:ring-2'
                      checked={checked}
                      disabled={disabled}
                      onChange={(event) =>
                        toggle(product.id, event.currentTarget.checked)
                      }
                    />
                    <span className='min-w-0 [overflow-wrap:anywhere]'>
                      {isWalletProduct(product) ? wallet.title : product.title}
                      <code className='text-muted-foreground block text-xs'>
                        {product.id}
                      </code>
                    </span>
                  </label>
                )
              })}
            </div>
            {(page > 1 || products.data?.has_more) && (
              <div className='flex flex-wrap items-center justify-end gap-2'>
                <Button
                  variant='ghost'
                  size='sm'
                  disabled={page === 1}
                  onClick={() => setPage(page - 1)}
                >
                  {t('Previous page')}
                </Button>
                <span className='text-muted-foreground text-xs tabular-nums'>
                  {t('Page {{page}}', { page })}
                </span>
                <Button
                  variant='ghost'
                  size='sm'
                  disabled={!products.data?.has_more}
                  onClick={() => setPage(page + 1)}
                >
                  {t('Next page')}
                </Button>
              </div>
            )}
          </>
        )}
      </CollapsibleContent>
    </Collapsible>
  )
}
