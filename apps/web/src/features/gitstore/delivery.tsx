/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'

import { gitStoreApi } from './api'
import { checkoutURL } from './request-state'
import { Amount, CopyValue, OrderState, RequestError } from './shared'
import type { AuthScope, Delivery, FileRecord } from './types'

export function GitStoreDelivery({ scope, initial, onClose }: { scope: AuthScope; initial: Delivery; onClose: () => void }) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const key = ['gitstore', scope.userId, scope.sessionId, 'delivery', initial.id]
  const query = useQuery({
    queryKey: key, queryFn: () => gitStoreApi.delivery(scope, initial.id), initialData: initial,
    retry: false, gcTime: 0,
    refetchInterval: (result) => result.state.data?.state === 'pending_payment' ? 5000 : false,
  })
  const [confirmResume, setConfirmResume] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const active = useRef(false)
  const order = query.data
  const delivered = order.state === 'fulfilled' || order.state === 'delivered_pending_settlement'
  const checkout = checkoutURL(order.checkout_url)
  async function resume() {
    if (active.current || order.state !== 'pending_payment') return
    active.current = true
    setBusy(true)
    setError(null)
    setConfirmResume(false)
    try {
      const value = await gitStoreApi.resume(scope, order.id)
      client.setQueryData(key, value)
      void client.invalidateQueries({ queryKey: ['gitstore', scope.userId, scope.sessionId, 'orders'] })
    } catch (failure) { setError(failure) }
    finally { active.current = false; setBusy(false) }
  }
  async function download(file: FileRecord) {
    if (active.current) return
    active.current = true
    setBusy(true)
    setError(null)
    try { await gitStoreApi.download(scope, order.id, file) }
    catch (failure) { setError(failure) }
    finally { active.current = false; setBusy(false) }
  }
  return <Dialog open onOpenChange={(open) => { if (!open && !busy) onClose() }}>
    <DialogContent showCloseButton={false} className='max-h-[85svh] min-w-0 max-w-[calc(100vw-1.5rem)] grid-cols-[minmax(0,1fr)] overflow-y-auto sm:max-w-2xl'>
      <DialogTitle className='min-w-0'>{order.product_title}</DialogTitle>
      <DialogDescription className='min-w-0 break-all'>{t('Order')} {order.id}</DialogDescription>
      <div className='min-w-0 space-y-6'>
        <div className='flex flex-wrap items-center justify-between gap-3'>
          <OrderState state={order.state} /><Amount value={order.total} />
        </div>
        <dl className='text-muted-foreground grid grid-cols-2 gap-x-4 gap-y-2 text-sm'>
          <dt>{t('Payment method')}</dt><dd className='break-all text-end'>{order.payment_method === 'balance' ? t('Account balance') : order.method === 'voucher' ? t('Voucher') : order.payment_method}</dd>
          <dt>{t('Platform fee')}</dt><dd className='text-end'><Amount value={{ amount: order.fee_amount, unit: 'credits' }} /></dd>
          <dt>{t('Seller proceeds')}</dt><dd className='text-end'><Amount value={{ amount: order.seller_amount, unit: 'credits' }} /></dd>
        </dl>
        <RequestError error={error || query.error} />
        {delivered ? <div className='min-w-0 space-y-5'>
          {(order.parts ?? []).map((part, index) => <section key={index} className='bg-muted/40 min-w-0 space-y-3 rounded-xl p-4'>
            {part.type === 'file' ? <div className='flex min-w-0 flex-wrap items-center justify-between gap-3'>
              <span className='min-w-0 break-all text-sm'>{part.file.filename}</span>
              <Button variant='outline' disabled={busy} onClick={() => void download(part.file)}>{t('Download file')}</Button>
            </div> : <><pre className='min-w-0 whitespace-pre-wrap break-all font-mono text-sm'>{part.text}</pre><CopyValue value={part.text} /></>}
          </section>)}
        </div> : order.state === 'pending_payment' && <div className='space-y-4'>
          <p className='text-muted-foreground text-sm'>{t('Payment is pending. This page checks the existing order without creating another charge.')}</p>
          {checkout && <Button role='link' render={<a href={checkout} target='_blank' rel='noopener noreferrer' />}>{t('Continue to payment')}</Button>}
          {confirmResume ? <div className='space-y-3'>
            <p className='text-sm'>{t('Resume the original payment for this order?')}</p>
            <div className='flex flex-wrap gap-2'>
              <Button disabled={busy} onClick={() => void resume()}>{t('Confirm and resume')}</Button>
              <Button variant='ghost' onClick={() => setConfirmResume(false)}>{t('Cancel')}</Button>
            </div>
          </div> : <Button variant='outline' disabled={busy || query.isFetching} onClick={() => setConfirmResume(true)}>{t('Resume this order')}</Button>}
        </div>}
        <div className='flex flex-wrap justify-end gap-2'>
          <Button variant='outline' disabled={query.isFetching || busy} onClick={() => void query.refetch()}>{t('Refresh status')}</Button>
          <Button variant='ghost' disabled={busy} onClick={onClose}>{t('Close')}</Button>
        </div>
      </div>
    </DialogContent>
  </Dialog>
}
