/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import type { UsageLog } from '../data/schema'
import type { LogOtherData } from '../types'

type ReceiptStateLog = Pick<
  UsageLog,
  | 'billing_basis'
  | 'state'
  | 'outcome'
  | 'request_result'
  | 'settlement_status'
  | 'refunded_credits'
  | 'status_code'
  | 'provider_http_status'
>
type ReceiptStateMetadata = Pick<
  LogOtherData,
  'billing_basis' | 'request_state' | 'status_code'
>
type ReceiptPresentation =
  | { status: 'in_progress'; label: 'In progress'; variant: 'neutral' }
  | { status: 'reconcile'; label: 'Reconciling'; variant: 'warning' }
  | { status: 'incomplete'; label: 'Incomplete'; variant: 'warning' }

/** The request state determines the presentation of native receipts. */
export function usageReceiptState(
  log: ReceiptStateLog,
  other: ReceiptStateMetadata | null = null
): ReceiptPresentation | undefined {
  if (nativeRequestStates(log, other)?.inProgress) {
    return { status: 'in_progress', label: 'In progress', variant: 'neutral' }
  }
  if (
    log.billing_basis !== 'incomplete' &&
    other?.billing_basis !== 'incomplete'
  ) {
    return undefined
  }
  return (log.state ?? other?.request_state) === 'reconcile'
    ? { status: 'reconcile', label: 'Reconciling', variant: 'warning' }
    : { status: 'incomplete', label: 'Incomplete', variant: 'warning' }
}

export function missingFinalUsageReceipt(
  log: ReceiptStateLog,
  other: ReceiptStateMetadata | null
): boolean {
  if (log.outcome !== null) return false
  const receipt = usageReceiptState(log, other)
  return receipt?.status === 'reconcile' || receipt?.status === 'incomplete'
}

export function usageLogStatusCode(
  log: Pick<UsageLog, 'status_code' | 'provider_http_status'>,
  other: Pick<LogOtherData, 'status_code'> | null
): number | undefined {
  const status =
    log.status_code ?? log.provider_http_status ?? other?.status_code
  return status != null &&
    Number.isInteger(status) &&
    status >= 100 &&
    status <= 599
    ? status
    : undefined
}

export const requestResultLabels = {
  success: 'Success',
  error: 'Error',
  disconnected: 'Disconnected or cancelled',
} as const

export const settlementStatusLabels = {
  pending: 'Awaiting usage receipt',
  settled: 'Settled',
  released: 'Released',
  refunded: 'Refunded',
} as const

export function nativeRequestStates(
  log: ReceiptStateLog,
  other: ReceiptStateMetadata | null
) {
  const state = log.state ?? other?.request_state
  if (!state && !log.settlement_status) return
  const settlement: UsageLog['settlement_status'] =
    log.settlement_status ??
    (state === 'settled'
      ? (log.refunded_credits ?? 0) > 0
        ? 'refunded'
        : 'settled'
      : state === 'released'
        ? 'released'
        : state === 'reserved' || state === 'streaming' || state === 'reconcile'
          ? 'pending'
          : undefined)
  const status = usageLogStatusCode(log, other)
  const active = state === 'reserved' || state === 'streaming'
  // Preserve recorded results. For an active row, concrete failure or outcome
  // evidence can also establish a result when the explicit field is null.
  const result: UsageLog['request_result'] =
    log.request_result !== undefined && !(active && log.request_result === null)
      ? log.request_result
      : log.outcome === 'completed'
        ? 'success'
        : log.outcome === 'cancelled'
          ? 'disconnected'
          : log.outcome === 'failed' || (status !== undefined && status >= 400)
            ? 'error'
            : null
  const inProgress =
    active && settlement === 'pending' && log.outcome == null && result === null
  const reconciling = state === 'reconcile' && settlement === 'pending'
  return { result, settlement, inProgress, reconciling }
}
