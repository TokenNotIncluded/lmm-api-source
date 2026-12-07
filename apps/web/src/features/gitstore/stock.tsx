/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQueryClient } from '@tanstack/react-query'
import { useRef, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'

import { gitStoreApi, isDefiniteFailure } from './api'
import { requestKey, stockItems } from './request-state'
import { GitStoreInputError, RequestError } from './shared'
import type { AuthScope } from './types'

export function GitStoreStock({ scope, productId }: { scope: AuthScope; productId: string }) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const [open, setOpen] = useState(false)
  const [inventory, setInventory] = useState('')
  const [busy, setBusy] = useState(false)
  const [saved, setSaved] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const request = useRef<{ items: string[]; key: string } | null>(null)
  const active = useRef(false)
  const locked = busy || request.current !== null

  async function replenish(event: FormEvent) {
    event.preventDefault()
    if (active.current) return
    setError(null)
    setSaved(false)
    if (!request.current) {
      const items = stockItems(inventory)
      if (!items) {
        setError(new GitStoreInputError('Add up to 1,000 unique codes, with at most 32 KB per code and 1 MB in total.'))
        return
      }
      request.current = { items, key: requestKey() }
    }
    const current = request.current
    active.current = true
    setBusy(true)
    try {
      await gitStoreApi.stock(scope, productId, current.items, current.key)
      request.current = null
      setInventory('')
      setSaved(true)
      setOpen(false)
      void client.invalidateQueries({ queryKey: ['gitstore', scope.userId, scope.sessionId, 'products'] })
    } catch (failure) {
      setError(failure)
      if (isDefiniteFailure(failure)) request.current = null
    } finally {
      active.current = false
      setBusy(false)
    }
  }

  return <div className='space-y-3'>
    {saved && <p role='status' className='text-success text-sm'>{t('Stock added')}</p>}
    {open ? <form onSubmit={(event) => void replenish(event)} className='max-w-3xl space-y-3'>
      <div className='space-y-2'><Label htmlFor={`gitstore-stock-${productId}`}>{t('New unique codes')}</Label><Textarea id={`gitstore-stock-${productId}`} rows={4} value={inventory} disabled={locked} onChange={(event) => setInventory(event.target.value)} /></div>
      <p className='text-muted-foreground text-xs'>{t('One unique code per line. Each code is delivered once.')}</p>
      <RequestError error={error} operation='stock' />
      <div className='flex flex-wrap gap-2'>
        <Button type='submit' disabled={busy}>{t(busy ? 'Submitting...' : request.current ? 'Resume original request' : 'Add stock')}</Button>
        <Button type='button' variant='ghost' disabled={locked} onClick={() => setOpen(false)}>{t('Cancel')}</Button>
      </div>
    </form> : <Button type='button' variant='outline' size='sm' onClick={() => { setOpen(true); setSaved(false); setError(null) }}>{t('Add stock')}</Button>}
  </div>
}
