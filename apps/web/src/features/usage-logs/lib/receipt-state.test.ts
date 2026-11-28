/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  missingFinalUsageReceipt,
  nativeRequestStates,
  usageLogStatusCode,
  usageReceiptState,
} from './receipt-state'

test('incomplete native receipts identify reconciliation separately', () => {
  assert.deepEqual(
    usageReceiptState({ billing_basis: 'incomplete', state: 'reconcile' }),
    { status: 'reconcile', label: 'Reconciling', variant: 'warning' }
  )
  for (const state of ['released', undefined]) {
    assert.deepEqual(
      usageReceiptState({ billing_basis: 'incomplete', state }),
      { status: 'incomplete', label: 'Incomplete', variant: 'warning' }
    )
  }
})

test('metadata-only incomplete basis uses its captured request state', () => {
  assert.equal(
    usageReceiptState(
      {},
      { billing_basis: 'incomplete', request_state: 'reconcile' }
    )?.status,
    'reconcile'
  )
  assert.equal(
    usageReceiptState(
      { state: 'streaming' },
      { billing_basis: 'incomplete', request_state: 'reconcile' }
    )?.status,
    'in_progress'
  )
})

test('unrelated native state names and legacy errors do not invent a receipt status', () => {
  for (const state of [undefined, 'reconcile', 'settled']) {
    assert.equal(usageReceiptState({ state }), undefined)
  }
  assert.equal(
    usageReceiptState(
      { billing_basis: 'net_consumption', state: 'settled' },
      { billing_basis: 'net_consumption', request_state: 'settled' }
    ),
    undefined
  )
})

test('reserved and streaming requests are active until a final result is recorded', () => {
  for (const state of ['reserved', 'streaming']) {
    const log = { state, billing_basis: 'incomplete', outcome: null }
    assert.deepEqual(usageReceiptState(log), {
      status: 'in_progress',
      label: 'In progress',
      variant: 'neutral',
    })
    assert.equal(missingFinalUsageReceipt(log, null), false)
  }
})

test('terminal result and HTTP errors take precedence over an active state', () => {
  const log = { state: 'streaming', billing_basis: 'incomplete', outcome: null }
  for (const result of ['success', 'error', 'disconnected'] as const) {
    assert.equal(
      nativeRequestStates({ ...log, request_result: result }, null)?.inProgress,
      false
    )
  }
  assert.deepEqual(
    nativeRequestStates(
      { ...log, request_result: null, provider_http_status: 403 },
      null
    ),
    {
      result: 'error',
      settlement: 'pending',
      inProgress: false,
      reconciling: false,
    }
  )
  assert.equal(
    nativeRequestStates({ ...log, settlement_status: 'settled' }, null)
      ?.inProgress,
    false
  )
  const reconcile = { ...log, state: 'reconcile' }
  assert.equal(missingFinalUsageReceipt(reconcile, null), true)
  assert.deepEqual(
    nativeRequestStates(
      { ...reconcile, request_result: null, provider_http_status: 403 },
      null
    ),
    {
      result: null,
      settlement: 'pending',
      inProgress: false,
      reconciling: true,
    }
  )
})

test('native HTTP status takes priority over historical metadata', () => {
  assert.equal(
    usageLogStatusCode(
      { status_code: 503, provider_http_status: 404 },
      { status_code: 400 }
    ),
    503
  )
  assert.equal(
    usageLogStatusCode({ provider_http_status: 404 }, { status_code: 400 }),
    404
  )
  assert.equal(usageLogStatusCode({}, { status_code: 400 }), 400)
  assert.equal(usageLogStatusCode({}, null), undefined)
  assert.equal(usageLogStatusCode({}, { status_code: 999 }), undefined)
})
