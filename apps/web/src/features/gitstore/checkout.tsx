/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useDeadlineClock } from '@/hooks/use-deadline-clock'

import { gitStoreApi, isDefiniteFailure } from './api'
import { currentQuote, requestKey } from './request-state'
import { Amount, RequestError } from './shared'
import type { AuthScope, OrderInput, Product, Quote } from './types'

export function GitStoreCheckout({ scope, product, pending, submit, onClose }: {
  scope: AuthScope
  product: Product
  pending: boolean
  submit: (input: OrderInput, quote: Quote) => Promise<void>
  onClose: () => void
}) {
  const { t, i18n } = useTranslation()
  const config = useQuery({ queryKey: ['gitstore', scope.userId, scope.sessionId, 'config', product.owner_id], queryFn: () => gitStoreApi.config(scope, product.owner_id), retry: false })
  const availableMethods = useMemo(() => product.payment_methods.filter((id) => product.price.amount === 0 || (config.data?.payment_methods ?? (config.data?.payments_available ? [{ id: 'balance' }] : [])).some((option) => option.id === id)), [product.payment_methods, product.price.amount, config.data])
  const [quantity, setQuantity] = useState('1')
  const [method, setMethod] = useState(product.payment_methods[0] ?? 'balance')
  const [quote, setQuote] = useState<Quote | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const active = useRef(false)
  const now = useDeadlineClock(quote ? [quote.expires_at * 1000] : [])
  const count = Number(quantity)
  const validQuantity = Number.isSafeInteger(count) && count >= 1 && count <= 100
  useEffect(() => {
    if (availableMethods.length && !availableMethods.includes(method)) { setMethod(availableMethods[0]); setQuote(null) }
  }, [availableMethods, method])
  const ready = quote !== null && currentQuote(quote, product, count, method, now)
  async function preview() {
    if (active.current || !validQuantity || pending) return
    active.current = true
    setBusy(true)
    setError(null)
    setQuote(null)
    try {
      const value = await gitStoreApi.quote(scope, product.id, count, method)
      if (!currentQuote(value, product, count, method)) throw new Error('invalid_quote')
      setQuote(value)
    } catch (failure) { setError(failure) }
    finally { active.current = false; setBusy(false) }
  }
  async function confirm() {
    if (active.current || pending || !quote || !currentQuote(quote, product, count, method)) return
    active.current = true
    setBusy(true)
    setError(null)
    try {
      await submit({ product_id: product.id, quantity: count, payment_method: method, quote_id: quote.quote_id, request_key: requestKey() }, quote)
      onClose()
    } catch (failure) {
      setError(failure)
      if (isDefiniteFailure(failure)) setQuote(null)
    } finally { active.current = false; setBusy(false) }
  }
  return <Dialog open onOpenChange={(open) => { if (!open && !busy) onClose() }}>
    <DialogContent showCloseButton={false} className='max-w-lg'>
      <DialogTitle>{t('Review purchase')}</DialogTitle>
      <DialogDescription>{product.title}</DialogDescription>
      <div className='space-y-5'>
        <div className='grid gap-4 sm:grid-cols-2'>
          <div className='space-y-2'>
            <Label htmlFor='gitstore-quantity'>{t('Quantity')}</Label>
            <Input id='gitstore-quantity' type='number' min={1} max={100} step={1} value={quantity} disabled={busy || pending} onChange={(event) => { setQuantity(event.target.value); setQuote(null) }} />
          </div>
          <div className='space-y-2'>
            <Label htmlFor='gitstore-payment'>{t('Payment method')}</Label>
            <select id='gitstore-payment' className='border-input bg-background min-h-11 w-full rounded-md border px-3 text-sm' value={method} disabled={busy || pending} onChange={(event) => { setMethod(event.target.value); setQuote(null) }}>
              {availableMethods.map((value) => <option key={value} value={value}>{value === 'balance' ? t('Account balance') : config.data?.payment_methods?.find((option) => option.id === value)?.label ?? t('Seller payment provider')}</option>)}
            </select>
          </div>
        </div>
        <RequestError error={error || config.error} />
        {pending && <p role='status' className='text-muted-foreground text-sm'>{t('This request is awaiting confirmation. Check its status before continuing.')}</p>}
        {quote && <dl className='space-y-3 text-sm'>
          <div className='flex justify-between gap-4'><dt>{t('Subtotal')}</dt><dd><Amount value={quote.subtotal} /></dd></div>
          <div className='flex justify-between gap-4'><dt>{t('Platform fee')}</dt><dd><Amount value={quote.fee} /></dd></div>
          <div className='text-muted-foreground flex justify-between gap-4'><dt>{t('Seller proceeds')}</dt><dd><Amount value={quote.seller_net} /></dd></div>
          <div className='flex justify-between gap-4 border-t pt-3 font-semibold'><dt>{t('Total to pay')}</dt><dd><Amount value={quote.total} /></dd></div>
        </dl>}
        {quote?.provider_currency === 'CNY' && Number.isSafeInteger(quote.provider_amount_minor) && <p className='text-sm font-medium'>{t('Provider charge')}: {new Intl.NumberFormat(i18n.language, { style: 'currency', currency: 'CNY' }).format(quote.provider_amount_minor! / 100)}</p>}
        {quote && !ready && <p role='status' className='text-muted-foreground text-sm'>{t('The quote expired. Review the total again.')}</p>}
        <div className='flex flex-wrap justify-end gap-2'>
          <Button variant='ghost' onClick={onClose} disabled={busy}>{t('Close')}</Button>
          {ready ? <Button onClick={() => void confirm()} disabled={busy || pending}>{t(busy ? 'Submitting...' : 'Confirm purchase')}</Button>
            : <Button onClick={() => void preview()} disabled={busy || pending || !validQuantity || !availableMethods.includes(method)}>{t(busy ? 'Loading...' : 'Review total')}</Button>}
        </div>
      </div>
    </DialogContent>
  </Dialog>
}
