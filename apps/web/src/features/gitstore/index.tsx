/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useInfiniteQuery, useQueryClient } from '@tanstack/react-query'
import { useRef, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import {
  StoreAuthenticationLoading,
  StoreLoading,
} from '@/features/store/shared'
import { useAuthStore } from '@/stores/auth-store'

import { gitStoreApi, GitStoreError, isDefiniteFailure } from './api'
import { GitStoreDelivery } from './delivery'
import { registerGitStoreTranslations } from './i18n'
import { GitStoreManage } from './manage'
import { GitStoreMerchantPayment } from './merchant-payment'
import { loadPending, requestKey, savePending } from './request-state'
import { Amount, OrderState, RequestError } from './shared'
import type { AuthScope, Delivery, PendingRequest } from './types'

export function GitStorePage() {
  const { t, i18n } = useTranslation()
  registerGitStoreTranslations(i18n)
  const user = useAuthStore((state) => state.auth.user)
  const session = useAuthStore((state) => state.auth.session)
  const bootstrap = useAuthStore((state) => state.auth.bootstrapState)
  if (!user || !session) {
    if (bootstrap !== 'complete') return <StoreAuthenticationLoading />
    return (
      <div className='space-y-5 py-10'>
        <h1 className='text-2xl font-semibold'>
          {t('Legacy Git orders and vouchers')}
        </h1>
        <p className='text-muted-foreground'>
          {t('Sign in to view past Git orders or redeem an issued voucher.')}
        </p>
        <Button
          role='link'
          render={<a href='/sign-in?redirect=%2Fstore%2Fgit' />}
        >
          {t('Sign in')}
        </Button>
      </div>
    )
  }
  return (
    <GitStoreWorkspace
      key={`${user.id}:${session.sid}`}
      scope={{ userId: user.id, sessionId: session.sid }}
    />
  )
}
export function GitStoreWorkspace({ scope }: { scope: AuthScope }) {
  const { t, i18n } = useTranslation()
  registerGitStoreTranslations(i18n)
  const client = useQueryClient()
  const [tab, setTab] = useState('orders')
  const [delivery, setDelivery] = useState<Delivery | null>(null)
  const [pending, setPending] = useState<PendingRequest | null>(() =>
    loadPending(scope)
  )
  const pendingRef = useRef(pending)
  const running = useRef(false)
  const [busy, setBusy] = useState(false)
  const [requestError, setRequestError] = useState<unknown>(null)
  const [lookupMissing, setLookupMissing] = useState(false)
  const prefix = ['gitstore', scope.userId, scope.sessionId]
  const orders = useInfiniteQuery({
    queryKey: [...prefix, 'orders'],
    initialPageParam: '',
    queryFn: ({ pageParam }) => gitStoreApi.orders(scope, pageParam),
    getNextPageParam: (page) => page.next || undefined,
    enabled: tab === 'orders',
    retry: false,
    refetchOnWindowFocus: false,
  })
  function remember(value: PendingRequest | null) {
    pendingRef.current = value
    savePending(scope, value)
    setPending(value)
  }
  function received(value: Delivery) {
    remember(null)
    setDelivery(value)
    void client.invalidateQueries({ queryKey: [...prefix, 'orders'] })
    void client.invalidateQueries({ queryKey: [...prefix, 'products'] })
  }
  async function redeem(code: string) {
    const current = pendingRef.current
    if (running.current || current?.kind === 'order') {
      throw new Error('request_in_progress')
    }
    const pendingRedeem = current ?? {
      kind: 'redeem' as const,
      request_key: requestKey(),
    }
    running.current = true
    remember(pendingRedeem)
    setBusy(true)
    setRequestError(null)
    setLookupMissing(false)
    try {
      received(await gitStoreApi.redeem(scope, code, pendingRedeem.request_key))
    } catch (failure) {
      if (isDefiniteFailure(failure)) remember(null)
      throw failure
    } finally {
      running.current = false
      setBusy(false)
    }
  }
  async function lookup() {
    const current = pendingRef.current
    if (!current || running.current) return
    running.current = true
    setBusy(true)
    setRequestError(null)
    setLookupMissing(false)
    try {
      received(
        await gitStoreApi.lookup(scope, current.kind, current.request_key)
      )
    } catch (failure) {
      if (failure instanceof GitStoreError && failure.status === 404) {
        setLookupMissing(true)
      } else {
        setRequestError(failure)
      }
    } finally {
      running.current = false
      setBusy(false)
    }
  }
  async function openOrder(id: string) {
    if (running.current) return
    running.current = true
    setBusy(true)
    setRequestError(null)
    try {
      setDelivery(await gitStoreApi.delivery(scope, id))
    } catch (failure) {
      setRequestError(failure)
    } finally {
      running.current = false
      setBusy(false)
    }
  }
  return (
    <div className='space-y-8 pb-12'>
      <header className='flex flex-wrap items-start justify-between gap-5 pt-3'>
        <div className='max-w-2xl space-y-2'>
          <h1 className='text-2xl font-semibold tracking-tight sm:text-3xl'>
            {t('Legacy Git orders and vouchers')}
          </h1>
          <p className='text-muted-foreground text-sm'>
            {t(
              'Git sales are closed. Existing orders and issued vouchers are still available.'
            )}
          </p>
        </div>
        <div className='flex flex-wrap gap-2'>
          <Button variant='ghost' render={<a href='/store/orders' />}>
            {t('Order history')}
          </Button>
          <Button variant='ghost' render={<a href='/store/support' />}>
            {t('Contact support')}
          </Button>
        </div>
      </header>
      <RequestError error={requestError} />
      {pending && (
        <section
          className='bg-muted/50 space-y-4 rounded-2xl p-5'
          aria-label={t('Pending request')}
        >
          <p role='status' className='text-sm'>
            {t(
              'This request is awaiting confirmation. Check its status before continuing.'
            )}
          </p>
          {pending.kind === 'order' && (
            <div className='flex flex-wrap gap-6 text-sm'>
              <span>
                {t('Total to pay')}: <Amount value={pending.quote.total} />
              </span>
              <span>
                {t('Platform fee')}: <Amount value={pending.quote.fee} />
              </span>
            </div>
          )}
          {lookupMissing && (
            <p className='text-muted-foreground text-sm'>
              {t(
                pending.kind === 'order'
                  ? 'No existing order was found. Check again or contact support.'
                  : 'No completed request was found. Check again or resume the original request.'
              )}
            </p>
          )}
          <div className='flex flex-wrap gap-2'>
            <Button
              variant='outline'
              disabled={busy}
              onClick={() => void lookup()}
            >
              {t('Check request status')}
            </Button>
            {pending.kind === 'redeem' && (
              <Button
                variant='ghost'
                disabled={busy}
                onClick={() => setTab('redeem')}
              >
                {t('Continue redemption')}
              </Button>
            )}
          </div>
        </section>
      )}
      <Tabs
        value={tab}
        onValueChange={(value) => setTab(String(value))}
        className='gap-6'
      >
        <TabsList
          variant='navigation'
          aria-label={t('Legacy Git orders and vouchers')}
        >
          <TabsTrigger value='orders'>{t('My orders')}</TabsTrigger>
          <TabsTrigger value='redeem'>{t('Redeem voucher')}</TabsTrigger>
          <TabsTrigger value='manage'>{t('Legacy seller tools')}</TabsTrigger>
        </TabsList>
        <TabsContent value='redeem' keepMounted>
          <RedeemVoucher pending={pending} busy={busy} submit={redeem} />
        </TabsContent>
        <TabsContent value='orders' keepMounted>
          <div className='space-y-4'>
            <RequestError error={orders.error} />
            <Button
              variant='outline'
              disabled={orders.isFetching}
              onClick={() => void orders.refetch()}
            >
              {t('Refresh status')}
            </Button>
            {orders.isPending ? (
              <StoreLoading />
            ) : (
              <div className='divide-y'>
                {!orders.data?.pages.some((page) => page.items.length) && (
                  <p className='text-muted-foreground py-10 text-sm'>
                    {t('Your purchases and redemptions will appear here.')}
                  </p>
                )}
                {orders.data?.pages
                  .flatMap((page) => page.items)
                  .map((order) => (
                    <div
                      key={order.id}
                      className='flex flex-wrap items-center justify-between gap-4 py-5'
                    >
                      <div className='min-w-0 space-y-1'>
                        <h2 className='font-medium break-words'>
                          {order.product_title}
                        </h2>
                        <OrderState state={order.state} />
                      </div>
                      <div className='flex flex-wrap items-center gap-4'>
                        <Amount value={order.total} />
                        <Button
                          variant='outline'
                          disabled={busy}
                          onClick={() => void openOrder(order.id)}
                        >
                          {t('View delivery')}
                        </Button>
                      </div>
                    </div>
                  ))}
              </div>
            )}
            {orders.hasNextPage && (
              <Button
                variant='outline'
                disabled={orders.isFetchingNextPage}
                onClick={() => void orders.fetchNextPage()}
              >
                {t('Load more')}
              </Button>
            )}
          </div>
        </TabsContent>
        <TabsContent value='manage' keepMounted>
          <div className='space-y-10'>
            <GitStoreManage scope={scope} active={tab === 'manage'} />
            <GitStoreMerchantPayment scope={scope} active={tab === 'manage'} />
          </div>
        </TabsContent>
      </Tabs>
      {delivery && (
        <GitStoreDelivery
          key={delivery.id}
          scope={scope}
          initial={delivery}
          onClose={() => setDelivery(null)}
        />
      )}
    </div>
  )
}
function RedeemVoucher({
  pending,
  busy,
  submit,
}: {
  pending: PendingRequest | null
  busy: boolean
  submit: (code: string) => Promise<void>
}) {
  const { t } = useTranslation()
  const [code, setCode] = useState('')
  const [error, setError] = useState<unknown>(null)
  const active = useRef(false)
  async function redeem(event: FormEvent) {
    event.preventDefault()
    if (!code.trim() || busy || active.current || pending?.kind === 'order') {
      return
    }
    active.current = true
    setError(null)
    try {
      await submit(code.trim())
      setCode('')
    } catch (failure) {
      setError(failure)
    } finally {
      active.current = false
    }
  }
  return (
    <form
      onSubmit={(event) => void redeem(event)}
      className='max-w-xl space-y-5 py-3'
    >
      <div className='space-y-2'>
        <Label htmlFor='gitstore-voucher'>{t('Voucher code')}</Label>
        <Input
          id='gitstore-voucher'
          autoComplete='off'
          spellCheck={false}
          value={code}
          disabled={busy || pending?.kind === 'order'}
          onChange={(event) => setCode(event.target.value)}
        />
      </div>
      <p className='text-muted-foreground text-sm'>
        {t(
          pending?.kind === 'redeem'
            ? 'Enter the same voucher code to resume the original request.'
            : 'Redeem once, then collect the same delivery again from My orders.'
        )}
      </p>
      <RequestError error={error} operation='redeem' />
      <Button
        type='submit'
        disabled={busy || !code.trim() || pending?.kind === 'order'}
      >
        {t(
          busy
            ? 'Submitting...'
            : pending?.kind === 'redeem'
              ? 'Resume original request'
              : 'Redeem and collect'
        )}
      </Button>
    </form>
  )
}
