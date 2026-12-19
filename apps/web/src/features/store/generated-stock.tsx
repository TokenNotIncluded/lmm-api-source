/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { useAuthStore } from '@/stores/auth-store'

import { storeApi, StoreAPIError } from './api'
import { storeRequestKey } from './utils'

const MAX_CODES = 100

export function StoreGeneratedStock({
  productId,
  variantId,
  userId,
  sessionId,
  disabled,
  onBusyChange,
  onAdded,
}: {
  productId: string
  variantId: string
  userId: number
  sessionId: string
  disabled: boolean
  onBusyChange: (busy: boolean) => void
  onAdded: () => Promise<void>
}) {
  const { t } = useTranslation()
  const field = useId()
  const heading = `${field}-heading`
  const [count, setCount] = useState('10')
  const [busy, setBusy] = useState(false)
  const [retry, setRetry] = useState(false)
  const [notice, setNotice] = useState<
    'replayed' | 'copied' | 'copyFailed' | null
  >(null)
  const [error, setError] = useState(false)
  // Plaintext must never enter a shared query cache or browser storage.
  const [codes, setCodes] = useState<string[] | null>(null)
  const attempt = useRef<{ count: number; key: string } | null>(null)
  const running = useRef(false)
  const visible = useRef(true)
  const mounted = useRef(true)
  const pageVersion = useRef(0)
  useEffect(() => {
    mounted.current = true
    visible.current = true
    function drop() {
      pageVersion.current++
      visible.current = false
      setCodes(null)
      setNotice(null)
      setRetry(Boolean(attempt.current))
      setError(Boolean(attempt.current))
    }
    function show() {
      visible.current = true
    }
    window.addEventListener('pagehide', drop)
    window.addEventListener('pageshow', show)
    return () => {
      mounted.current = false
      visible.current = false
      onBusyChange(false)
      window.removeEventListener('pagehide', drop)
      window.removeEventListener('pageshow', show)
    }
  }, [onBusyChange])

  const size = Number(count)
  const valid = Number.isInteger(size) && size >= 1 && size <= MAX_CODES
  function stillCurrent() {
    const auth = useAuthStore.getState().auth
    return (
      visible.current &&
      auth.user?.id === userId &&
      auth.session?.sid === sessionId
    )
  }

  async function generate() {
    if (!valid || disabled || running.current || codes || !stillCurrent()) {
      return
    }
    const request = attempt.current ?? { count: size, key: storeRequestKey() }
    attempt.current = request
    const version = pageVersion.current
    const currentPage = () => stillCurrent() && version === pageVersion.current
    running.current = true
    setBusy(true)
    onBusyChange(true)
    setError(false)
    setNotice(null)
    try {
      const result = await storeApi.generateVariantStock(
        productId,
        variantId,
        request.count,
        request.key,
        { userId, sessionId }
      )
      if (!currentPage()) return
      if (
        result.added !== request.count ||
        typeof result.generated !== 'boolean'
      ) {
        throw new Error('invalid stock generation response')
      }
      if (result.generated) {
        if (
          !Array.isArray(result.items) ||
          result.items.length !== result.added ||
          !result.items.every(
            (code) =>
              typeof code === 'string' &&
              code.length > 0 &&
              !/[\r\n]/.test(code)
          )
        ) {
          throw new Error('invalid stock generation response')
        }
        setCodes(result.items)
      } else {
        setNotice('replayed')
      }
      attempt.current = null
      setRetry(false)
      // Counts are secondary to the one-time receipt; a read failure must not
      // turn a confirmed generation into another mutation.
      void onAdded().catch(() => {})
    } catch (failure) {
      if (!currentPage()) return
      const status =
        failure instanceof StoreAPIError ? failure.status : undefined
      const definitive =
        status !== undefined && [400, 401, 403, 404, 409, 422].includes(status)
      if (definitive) attempt.current = null
      setRetry(!definitive)
      setError(true)
    } finally {
      running.current = false
      if (mounted.current) {
        setBusy(false)
        onBusyChange(false)
      }
    }
  }

  async function copyCodes() {
    if (!codes || !stillCurrent()) return
    try {
      await navigator.clipboard.writeText(codes.join('\n'))
      if (stillCurrent()) setNotice('copied')
    } catch {
      if (stillCurrent()) setNotice('copyFailed')
    }
  }

  function exportCodes() {
    if (!codes || !stillCurrent()) return
    const url = URL.createObjectURL(
      new Blob([codes.join('\n'), '\n'], { type: 'text/plain;charset=utf-8' })
    )
    const download = document.createElement('a')
    download.href = url
    download.download = 'activation-keys.txt'
    download.click()
    window.setTimeout(() => URL.revokeObjectURL(url), 1000)
  }

  return (
    <section className='space-y-3 border-t pt-4' aria-labelledby={heading}>
      <h2 className='text-sm font-semibold' id={heading}>
        {t('Generate stock codes')}
      </h2>
      {codes ? (
        <>
          <p className='text-muted-foreground text-sm'>
            {t(
              'These codes are shown only once. Copy or export them before closing.'
            )}
          </p>
          <Textarea
            aria-label={t('Generated codes')}
            rows={6}
            readOnly
            value={codes.join('\n')}
            className='font-mono'
          />
          <div className='flex flex-wrap gap-2'>
            <Button type='button' onClick={() => void copyCodes()}>
              {t('Copy generated codes')}
            </Button>
            <Button type='button' variant='outline' onClick={exportCodes}>
              {t('Export generated codes')}
            </Button>
            <Button
              type='button'
              variant='ghost'
              onClick={() => {
                setCodes(null)
                setNotice(null)
              }}
            >
              {t('Done')}
            </Button>
          </div>
        </>
      ) : (
        <form
          className='flex flex-wrap items-end gap-2'
          onSubmit={(event) => {
            event.preventDefault()
            void generate()
          }}
        >
          <div className='space-y-1'>
            <Label htmlFor={field}>{t('Number of codes')}</Label>
            <Input
              id={field}
              type='number'
              min={1}
              max={MAX_CODES}
              step={1}
              required
              value={count}
              disabled={disabled || busy || retry}
              onChange={(event) => setCount(event.target.value)}
            />
          </div>
          <Button type='submit' disabled={disabled || busy || !valid}>
            {t(retry ? 'Retry the same generation' : 'Generate stock codes')}
          </Button>
        </form>
      )}
      {error && (
        <p role='alert' className='text-destructive text-sm'>
          {t(
            retry
              ? 'Generation could not be confirmed. Retry the same request to avoid adding duplicate stock.'
              : 'Codes could not be generated. Check inventory and try again.'
          )}
        </p>
      )}
      {notice && (
        <p role='status' className='text-muted-foreground text-sm'>
          {t(
            notice === 'replayed'
              ? 'The codes were already added. They cannot be displayed again.'
              : notice === 'copied'
                ? 'Copied'
                : 'Copy failed. Select and copy the text manually.'
          )}
        </p>
      )}
    </section>
  )
}
