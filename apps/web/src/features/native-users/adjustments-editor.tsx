/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useWalletCurrency } from '@/hooks/use-wallet-currency'
import {
  displayAmountToQuota,
  formatExactQuotaInCurrency,
} from '@/lib/currency'
import { useAuthStore } from '@/stores/auth-store'
import type { WalletDisplayCurrency } from '@/stores/wallet-currency-preference-store'

import { isCurrentNativeUsersScope, type NativeUsersScope } from './access'
import {
  adjustmentDraftSchema,
  adjustmentEstimate,
  adjustUserBalance,
  readAdjustmentReceipt,
  type AdjustmentDraft,
  type AdjustmentReceipt,
} from './adjustments-api'
import type { NativeUser } from './contract'
import { NativeProfileFailure } from './profile-api'

export function NativeBalanceAdjustment({
  scope,
  userId,
  wallet,
  onUpdated,
  onAccessDenied,
  open: controlledOpen,
  onOpenChange,
}: {
  scope: NativeUsersScope
  userId: string
  wallet: Extract<NativeUser['wallet'], { status: 'available' }>
  onUpdated: () => void
  onAccessDenied: () => void
  open?: boolean
  onOpenChange?: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const auth = useAuthStore((state) => state.auth)
  const [localOpen, setLocalOpen] = useState(false)
  const open = controlledOpen ?? localOpen
  const setOpen = useCallback(
    (value: boolean) => {
      setLocalOpen(value)
      onOpenChange?.(value)
    },
    [onOpenChange]
  )
  const [amount, setAmount] = useState('')
  const { config } = useWalletCurrency()
  const [currency, setCurrency] = useState<WalletDisplayCurrency>('CREDIT')
  const [action, setAction] = useState<'grant' | 'deduct' | 'overwrite'>(
    'grant'
  )
  const [review, setReview] = useState<AdjustmentDraft>()
  const [reason, setReason] = useState('')
  const [pending, setPending] = useState<AdjustmentDraft>()
  const [result, setResult] = useState<AdjustmentReceipt>()
  const [notice, setNotice] = useState('')
  const [busy, setBusy] = useState(false)
  const [storageBlocked, setStorageBlocked] = useState(false)
  const sending = useRef(false)
  // Retain the exact operation through reloads without persisting credentials.
  const storageKey = `lmm-admin-adjustment:${scope.userId}:${userId}`
  useEffect(() => {
    if (!isCurrentNativeUsersScope(scope)) setOpen(false)
  }, [auth.user?.id, auth.user?.role, auth.session?.sid, scope, setOpen])
  const { userId: actor, sessionId, role } = scope
  useEffect(() => {
    if (!open || !isCurrentNativeUsersScope({ userId: actor, sessionId, role })) return
    setNotice('')
    setStorageBlocked(false)
    try {
      const raw = sessionStorage.getItem(storageKey)
      if (raw) {
        const saved = adjustmentDraftSchema.parse(JSON.parse(raw))
        setPending(saved)
        setCurrency('CREDIT')
        setAction(
          saved.overwrite
            ? 'overwrite'
            : saved.delta_units.startsWith('-')
              ? 'deduct'
              : 'grant'
        )
        setAmount(
          saved.overwrite?.target_units ?? saved.delta_units.replace(/^-/, '')
        )
        setReason(saved.reason)
      }
    } catch {
      setStorageBlocked(true)
      setNotice(t('Request failed'))
    }
  }, [open, storageKey, actor, sessionId, role, t])
  const amountInCredits =
    currency === 'CREDIT'
      ? /^(?:0|[1-9][0-9]{0,18})$/.test(amount)
        ? BigInt(amount)
        : null
      : (() => {
          if (!/^\d+(?:\.\d+)?$/.test(amount)) return null
          const value = displayAmountToQuota(amount, currency, config)
          return Number.isSafeInteger(value) && value >= 0
            ? BigInt(value)
            : null
        })()
  const beforeWallet = review?.overwrite?.wallet_units ?? wallet.wallet_units
  const beforeDebt = review?.overwrite?.debt_units ?? wallet.debt_units
  let signed = ''
  if (review) {
    signed = review.delta_units
  } else if (amountInCredits !== null) {
    const spendable = BigInt(beforeWallet)
    const delta =
      action === 'grant'
        ? amountInCredits
        : action === 'deduct'
          ? -amountInCredits
          : amountInCredits -
            spendable +
            (amountInCredits > spendable ? BigInt(beforeDebt) : 0n)
    signed = delta.toString()
  }
  const estimate = adjustmentEstimate(beforeWallet, beforeDebt, signed)
  const display = (value: string) =>
    currency === 'CREDIT'
      ? value
      : formatExactQuotaInCurrency(value, currency, undefined, config)
  async function execute(draft: AdjustmentDraft, read: boolean) {
    if (sending.current || !isCurrentNativeUsersScope(scope)) return
    sending.current = true
    setBusy(true)
    setNotice('')
    try {
      const receipt = read
        ? await readAdjustmentReceipt(scope, userId, draft)
        : await adjustUserBalance(scope, userId, draft)
      if (!isCurrentNativeUsersScope(scope)) return
      setResult(receipt)
      setPending(undefined)
      // A saved receipt is permanent. Clearing failure cannot cause a duplicate:
      // opening the retained draft only rechecks/retries the same operation key.
      try {
        sessionStorage.removeItem(storageKey)
      } catch {
        /* retain exact key */
      }
      if (receipt.status === 'posted') toast.success(t('Adjustment posted'))
      else toast.error(t('Adjustment rejected'))
      onUpdated()
    } catch (error) {
      if (!isCurrentNativeUsersScope(scope)) return
      const kind =
        error instanceof NativeProfileFailure ? error.kind : 'unknown'
      if (kind === 'forbidden') {
        setOpen(false)
        onAccessDenied()
      } else if (kind === 'conflict' && draft.overwrite && !read) {
        try {
          sessionStorage.removeItem(storageKey)
          setPending(undefined)
        } catch {
          setStorageBlocked(true)
        }
        setNotice(
          t(
            'The wallet balance changed. Review the current balance and try again.'
          )
        )
        onUpdated()
      } else {
        setNotice(
          t(
            kind === 'conflict'
              ? 'Operation ID is already used for a different adjustment.'
              : 'Save result is unknown. Check the original operation before continuing.'
          )
        )
      }
    } finally {
      sending.current = false
      setBusy(false)
    }
  }
  function submit(event: FormEvent) {
    event.preventDefault()
    if (
      pending ||
      result ||
      busy ||
      storageBlocked ||
      !isCurrentNativeUsersScope(scope)
    ) {
      return
    }
    try {
      if (!estimate) return
      const draft =
        review ??
        adjustmentDraftSchema.parse({
          operation_key: crypto.randomUUID(),
          delta_units: signed,
          ...(action === 'overwrite' && amountInCredits !== null
            ? {
                overwrite: {
                  wallet_units: beforeWallet,
                  debt_units: beforeDebt,
                  target_units: amountInCredits.toString(),
                },
              }
            : {}),
          reason,
        })
      if (!review) {
        setReview(draft)
        return
      }
      // Never dispatch an operation whose recovery record failed to persist.
      sessionStorage.setItem(storageKey, JSON.stringify(draft))
      setPending(draft)
      setReview(undefined)
      void execute(draft, false)
    } catch {
      setNotice(t('Invalid input'))
    }
  }
  function close() {
    if (busy) return
    setOpen(false)
    if (!pending) {
      setReview(undefined)
      setResult(undefined)
      setAction('grant')
      setCurrency('CREDIT')
      setAmount('')
      setReason('')
    }
  }
  return (
    <>
      {controlledOpen === undefined && (
        <Button
          type='button'
          variant='outline'
          size='sm'
          onClick={() => {
            if (isCurrentNativeUsersScope(scope)) setOpen(true)
          }}
        >
          {t('Adjust balance')}
        </Button>
      )}
      <Dialog
        open={open}
        onOpenChange={(value) => {
          if (!value) close()
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>
              {t('Adjust balance')} · {userId}
            </DialogTitle>
            <DialogDescription>
              {t('Review the change to this personal wallet in Core credits.')}
            </DialogDescription>
          </DialogHeader>
          {notice && (
            <Alert role='alert'>
              <AlertDescription>{notice}</AlertDescription>
            </Alert>
          )}
          {result ? (
            <Alert role='status'>
              <AlertDescription>
                <p>
                  {t(
                    result.status === 'posted'
                      ? 'Adjustment posted'
                      : 'Adjustment rejected'
                  )}
                </p>
                <p className='font-mono break-all'>
                  {result.operation_key} · {result.delta_units}
                </p>
                {result.journal_id && (
                  <p className='font-mono'>#{result.journal_id}</p>
                )}
                {result.rejection && <p>{result.rejection}</p>}
              </AlertDescription>
            </Alert>
          ) : (
            <form onSubmit={submit} className='space-y-4'>
              <fieldset
                disabled={busy || Boolean(pending || review)}
                className='flex flex-wrap gap-4'
              >
                <legend className='sr-only'>{t('Adjustment type')}</legend>
                <label>
                  <input
                    type='radio'
                    name={`adjustment-type-${userId}`}
                    checked={action === 'grant'}
                    onChange={() => setAction('grant')}
                  />{' '}
                  {t('Grant credits')}
                </label>
                <label>
                  <input
                    type='radio'
                    name={`adjustment-type-${userId}`}
                    checked={action === 'deduct'}
                    onChange={() => setAction('deduct')}
                  />{' '}
                  {t('Deduct credits')}
                </label>
                <label>
                  <input
                    type='radio'
                    name={`adjustment-type-${userId}`}
                    checked={action === 'overwrite'}
                    onChange={() => setAction('overwrite')}
                  />{' '}
                  {t('Set spendable balance')}
                </label>
              </fieldset>
              <div className='space-y-2'>
                <Label htmlFor={`adjustment-currency-${userId}`}>
                  {t('Currency')}
                </Label>
                <select
                  id={`adjustment-currency-${userId}`}
                  className='border-input bg-background min-h-11 w-full rounded-md border px-3 text-sm'
                  value={currency}
                  disabled={busy || Boolean(pending || review)}
                  onChange={(event) => {
                    const value = event.target.value
                    if (
                      value === 'CREDIT' ||
                      value === 'USD' ||
                      value === 'CNY'
                    ) {
                      setCurrency(value)
                      setAmount('')
                    }
                  }}
                >
                  <option value='CREDIT'>{t('Credits')}</option>
                  <option value='USD'>USD</option>
                  <option value='CNY'>CNY</option>
                </select>
              </div>
              <div className='space-y-2'>
                <Label htmlFor={`adjustment-amount-${userId}`}>
                  {currency === 'CREDIT'
                    ? t('Amount (Core credits)')
                    : t('Amount')}
                </Label>
                <Input
                  id={`adjustment-amount-${userId}`}
                  value={amount}
                  onChange={(event) => setAmount(event.target.value)}
                  inputMode={currency === 'CREDIT' ? 'numeric' : 'decimal'}
                  required
                  maxLength={24}
                  disabled={busy || Boolean(pending || review)}
                />
              </div>
              <div className='space-y-2'>
                <Label htmlFor={`adjustment-reason-${userId}`}>
                  {t('Audit reason')}
                </Label>
                <Input
                  id={`adjustment-reason-${userId}`}
                  value={reason}
                  onChange={(event) => setReason(event.target.value)}
                  required
                  maxLength={250}
                  disabled={busy || Boolean(pending || review)}
                />
              </div>
              {!pending && (
                <div className='space-y-2 text-sm'>
                  <p>
                    {!signed || signed.startsWith('-')
                      ? t(
                          'Funding source: personal spendable wallet. Deductions post to platform revenue.'
                        )
                      : t(
                          'Funding source: platform clearing account. Grants repay wallet debt first.'
                        )}
                  </p>
                  <dl className='grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 tabular-nums'>
                    <dt>{t('Spendable wallet')}</dt>
                    <dd>{display(beforeWallet)}</dd>
                    {signed && (
                      <>
                        <dt>{t('Adjustment')}</dt>
                        <dd>
                          {signed.startsWith('-') ? '' : '+'}
                          {display(signed)}
                          {currency !== 'CREDIT' && (
                            <span className='text-muted-foreground'>
                              {' '}
                              ({signed} {t('Credits')})
                            </span>
                          )}
                        </dd>
                      </>
                    )}
                    {estimate && (
                      <>
                        <dt>{t('Estimated spendable balance')}</dt>
                        <dd>{display(estimate.wallet)}</dd>
                        <dt>{t('Debt before / after')}</dt>
                        <dd>
                          {display(beforeDebt)} → {display(estimate.debt)}
                        </dd>
                        <dt>{t('Economic position')}</dt>
                        <dd>
                          {display(
                            (
                              BigInt(beforeWallet) - BigInt(beforeDebt)
                            ).toString()
                          )}{' '}
                          →{' '}
                          {display(
                            (
                              BigInt(estimate.wallet) - BigInt(estimate.debt)
                            ).toString()
                          )}
                        </dd>
                      </>
                    )}
                  </dl>
                  {amount && !estimate && (
                    <p role='alert'>
                      {signed
                        ? t('This amount exceeds the wallet or ledger limit.')
                        : t('Invalid input')}
                    </p>
                  )}
                </div>
              )}
              {pending && (
                <p className='font-mono text-sm break-all'>
                  {pending.operation_key}
                </p>
              )}
              <DialogFooter>
                <Button
                  type='button'
                  variant='outline'
                  disabled={busy}
                  onClick={close}
                >
                  {t('Close')}
                </Button>
                {review && (
                  <Button
                    type='button'
                    variant='ghost'
                    disabled={busy}
                    onClick={() => setReview(undefined)}
                  >
                    {t('Back to editing')}
                  </Button>
                )}
                {pending ? (
                  <>
                    <Button
                      type='button'
                      variant='outline'
                      disabled={busy}
                      onClick={() => void execute(pending, true)}
                    >
                      {t('Check adjustment receipt')}
                    </Button>
                    <Button
                      type='button'
                      disabled={busy}
                      onClick={() => void execute(pending, false)}
                    >
                      {t('Retry same adjustment')}
                    </Button>
                  </>
                ) : (
                  <Button
                    type='submit'
                    disabled={
                      busy || storageBlocked || !estimate || !reason.trim()
                    }
                  >
                    {review ? t('Confirm') : t('Review changes')}
                  </Button>
                )}
              </DialogFooter>
            </form>
          )}
        </DialogContent>
      </Dialog>
    </>
  )
}
