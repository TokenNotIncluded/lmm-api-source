/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'

import { GitStoreError } from './api'
import type { Money, Order } from './types'

export function Amount({ value }: { value: Money | undefined }) {
  const { t, i18n } = useTranslation()
  if (!value || value.unit !== 'credits' || !Number.isSafeInteger(value.amount) || value.amount < 0) return <span>—</span>
  return <span className='tabular-nums'>{t('{{amount}} credits', { amount: new Intl.NumberFormat(i18n.language).format(value.amount) })}</span>
}
export class GitStoreInputError extends Error {}

export function PaymentMethod({ value, label }: { value: string; label?: string }) {
  const { t } = useTranslation()
  if (value === 'balance') return <>{t('Account balance')}</>
  if (value === 'seller_epay') return <>{t('Seller payment provider')}</>
  if (value === 'voucher') return <>{t('Voucher')}</>
  return <>{label ?? value}</>
}

const failureMessages: Record<string, string> = {
  gitstore_sold_out: 'This product is sold out. Ask the seller to add stock.',
  gitstore_voucher_expired: 'This voucher has expired. Ask the seller for a new one.',
  gitstore_voucher_revoked: 'This voucher was revoked. Contact the seller.',
  gitstore_payment_rejected: 'Payment was rejected. Check your balance or payment method before trying again.',
  gitstore_payments_unavailable: 'Payments are unavailable. Try again later.',
}

export function RequestError({ error, operation }: { error: unknown; operation?: 'redeem' | 'stock' }) {
  const { t } = useTranslation()
  if (!error) return null
  const code = error instanceof GitStoreError ? error.code : undefined
  const conflict = code === 'gitstore_conflict' && operation === 'redeem'
    ? 'Check My orders for an existing delivery, or ask the seller to check this voucher.'
    : code === 'gitstore_conflict' && operation === 'stock'
      ? 'Some codes may already exist. Refresh the stock and use only new codes.'
      : undefined
  const message = error instanceof GitStoreInputError ? error.message : conflict ?? failureMessages[code ?? ''] ?? (error instanceof GitStoreError && error.status === 409
    ? 'The price or request state changed. Refresh before starting again.'
    : error instanceof GitStoreError && error.status === 503
      ? 'Git Store is not available yet. Existing shop orders remain accessible.'
      : 'The request could not be completed. Your input is preserved.')
  return <p role='alert' className='text-destructive text-sm'>{t(message)}</p>
}
export function OrderState({ state }: { state: Order['state'] }) {
  const { t } = useTranslation()
  const labels = {
    pending_payment: 'Payment pending',
    delivered_pending_settlement: 'Ready to collect',
    fulfilled: 'Completed',
    rejected: 'Order rejected',
  } as const
  return <span className='text-muted-foreground text-xs'>{t(labels[state] ?? 'Payment pending')}</span>
}
export function CopyValue({ value }: { value: string }) {
  const { t } = useTranslation()
  const [status, setStatus] = useState<'copied' | 'failed' | null>(null)
  return <div className='space-y-2'>
    <Button type='button' size='sm' variant='outline' onClick={() => {
      void navigator.clipboard.writeText(value).then(() => setStatus('copied'), () => setStatus('failed'))
    }}>{t(status === 'copied' ? 'Copied' : 'Copy')}</Button>
    {status === 'failed' && <p role='alert' className='text-destructive text-xs'>{t('Copy failed. Select and copy the text manually.')}</p>}
  </div>
}
