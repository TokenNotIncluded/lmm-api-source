/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'

import { gitStoreApi, GitStoreError, isDefiniteFailure } from './api'
import { creditAmount } from './request-state'
import { RequestError } from './shared'
import type { AuthScope, MerchantPayment } from './types'

type Draft = { enabled: boolean; merchant: string; endpoint: string; type: MerchantPayment['payment_type']; rate: string; maximum: string }
function draftFrom(value: MerchantPayment): Draft {
  return { enabled: value.enabled, merchant: value.merchant_id, endpoint: value.endpoint, type: value.payment_type, rate: String(value.credits_per_minor), maximum: String(value.max_order_credits) }
}
export function GitStoreMerchantPayment({ scope, active }: { scope: AuthScope; active: boolean }) {
  const { t, i18n } = useTranslation()
  const client = useQueryClient()
  const key = ['gitstore', scope.userId, scope.sessionId, 'merchant-payment']
  const query = useQuery({ queryKey: key, queryFn: () => gitStoreApi.merchantPayment(scope), enabled: active, retry: false, refetchOnWindowFocus: false })
  const [current, setCurrent] = useState<MerchantPayment | null>(null)
  const [draft, setDraft] = useState<Draft | null>(null)
  const [secret, setSecret] = useState('')
  const [authorized, setAuthorized] = useState(false)
  const [busy, setBusy] = useState(false)
  const [uncertain, setUncertain] = useState(false)
  const [notice, setNotice] = useState<'saved' | 'refreshed' | null>(null)
  const [error, setError] = useState<unknown>(null)
  const saving = useRef(false)
  useEffect(() => {
    if (query.data && !current) { setCurrent(query.data); setDraft(draftFrom(query.data)) }
  }, [query.data, current])
  function update(value: Partial<Draft>) {
    setDraft((current) => current ? { ...current, ...value } : null)
    setAuthorized(false)
    setNotice(null)
  }
  async function refresh() {
    if (saving.current) return
    const result = await query.refetch()
    if (result.data && !result.error) {
      setCurrent(result.data); setDraft(draftFrom(result.data)); setSecret(''); setAuthorized(false); setUncertain(false); setError(null); setNotice('refreshed')
    }
  }
  async function save(event: FormEvent) {
    event.preventDefault()
    if (saving.current || !current || !draft || uncertain) return
    const rate = creditAmount(draft.rate)
    const maximum = creditAmount(draft.maximum)
    if (draft.enabled && (!authorized || !rate || !maximum || (!current.key_configured && !secret))) return
    saving.current = true
    setBusy(true)
    setError(null)
    setNotice(null)
    try {
      const value = await gitStoreApi.saveMerchantPayment(scope, {
        expected_revision: current.revision, enabled: draft.enabled,
        merchant_id: draft.merchant.trim(), endpoint: draft.endpoint.trim(), payment_type: draft.type, currency: 'CNY',
        credits_per_minor: rate ?? current.credits_per_minor, max_order_credits: maximum ?? current.max_order_credits,
        ...(draft.enabled && secret ? { secret_key: secret } : {}),
        authorize_fee: draft.enabled && authorized,
        ...(draft.enabled ? { accepted_fee_basis_points: current.fee_basis_points } : {}),
      })
      setCurrent(value); setDraft(draftFrom(value)); setSecret(''); setAuthorized(false); setNotice('saved')
      client.setQueryData(key, value)
      void client.invalidateQueries({ queryKey: ['gitstore', scope.userId, scope.sessionId, 'config'] })
    } catch (failure) {
      setError(failure)
      if (!isDefiniteFailure(failure) || (failure instanceof GitStoreError && failure.status === 409)) setUncertain(true)
    } finally { saving.current = false; setBusy(false) }
  }
  return <section className='max-w-3xl space-y-5 border-t pt-8'>
    <div className='space-y-2'><h2 className='text-lg font-semibold'>{t('Your payment provider')}</h2><p className='text-muted-foreground text-sm'>{t('This provider receives the sale payment. The platform fee is charged to your account balance.')}</p></div>
    <RequestError error={error || query.error} />
    {current && draft ? <form onSubmit={(event) => void save(event)} className='space-y-5'>
      <label className='flex items-center gap-3 text-sm'><input type='checkbox' checked={draft.enabled} disabled={busy || uncertain} onChange={(event) => { setDraft({ ...draft, enabled: event.target.checked }); setAuthorized(false); if (!event.target.checked) setSecret('') }} />{t('Enable my payment provider')}</label>
      <fieldset disabled={busy || uncertain || !draft.enabled} className='grid gap-5 sm:grid-cols-2'>
        <div className='space-y-2'><Label htmlFor='gitstore-merchant'>{t('Merchant ID')}</Label><Input id='gitstore-merchant' value={draft.merchant} required={draft.enabled} autoComplete='off' onChange={(event) => update({ merchant: event.target.value })} /></div>
        <div className='space-y-2'><Label htmlFor='gitstore-endpoint'>{t('Payment provider URL')}</Label><Input id='gitstore-endpoint' type='url' value={draft.endpoint} required={draft.enabled} placeholder='https://' onChange={(event) => update({ endpoint: event.target.value })} /></div>
        <div className='space-y-2'><Label htmlFor='gitstore-payment-type'>{t('Payment method')}</Label><select id='gitstore-payment-type' className='border-input bg-background min-h-11 w-full rounded-md border px-3 text-sm' value={draft.type} onChange={(event) => update({ type: event.target.value as Draft['type'] })}><option value='alipay'>{t('Alipay')}</option><option value='wxpay'>{t('WeChat Pay')}</option><option value='qqpay'>{t('QQ Wallet')}</option></select></div>
        <div className='space-y-2'><Label htmlFor='gitstore-provider-secret'>{t('Provider secret')}</Label><Input id='gitstore-provider-secret' type='password' autoComplete='new-password' value={secret} onChange={(event) => { setSecret(event.target.value); setAuthorized(false); setNotice(null) }} /><p className='text-muted-foreground text-xs'>{t(current.key_configured ? 'A secret is configured. Leave this empty to keep it.' : 'Your provider secret is saved privately and is never displayed again.')}</p></div>
        <div className='space-y-2'><Label htmlFor='gitstore-native-rate'>{t('Credits per CNY 0.01')}</Label><Input id='gitstore-native-rate' type='number' min={1} step={1} value={draft.rate} required={draft.enabled} onChange={(event) => update({ rate: event.target.value })} /></div>
        <div className='space-y-2'><Label htmlFor='gitstore-order-maximum'>{t('Maximum order amount (credits)')}</Label><Input id='gitstore-order-maximum' type='number' min={1} step={1} value={draft.maximum} required={draft.enabled} onChange={(event) => update({ maximum: event.target.value })} /></div>
      </fieldset>
      {draft.enabled && <label className='flex items-start gap-3 text-sm leading-relaxed'><input type='checkbox' className='mt-1' checked={authorized} disabled={busy || uncertain} onChange={(event) => setAuthorized(event.target.checked)} /><span>{t('Allow the platform to reserve the {{rate}}% fee from my balance for orders up to {{amount}} credits.', { rate: new Intl.NumberFormat(i18n.language).format(current.fee_basis_points / 100), amount: draft.maximum })}</span></label>}
      {uncertain && <p role='status' className='text-muted-foreground text-sm'>{t('The save result is unknown. Refresh settings before saving again.')}</p>}
      {notice && <p role='status' className='text-success text-sm'>{t(notice === 'saved' ? 'Payment settings saved' : 'Settings refreshed. Review them before saving.')}</p>}
      <div className='flex flex-wrap gap-2'>
        <Button type='submit' disabled={busy || uncertain || (draft.enabled && !authorized)}>{t(busy ? 'Saving...' : 'Save payment settings')}</Button>
        <Button type='button' variant='outline' disabled={busy || query.isFetching} onClick={() => void refresh()}>{t('Refresh settings')}</Button>
      </div>
    </form> : query.isPending ? <p role='status' className='text-muted-foreground text-sm'>{t('Loading...')}</p> : <Button variant='outline' disabled={query.isFetching} onClick={() => void query.refetch()}>{t('Retry')}</Button>}
  </section>
}
