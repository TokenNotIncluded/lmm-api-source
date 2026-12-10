/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { relayAuthTarget, relayWalletRedirect } from './relay-navigation'

const origin = 'https://console.example.test'

test('relay sign-in and registration resume the selected product and quantity', () => {
  for (const href of [
    '/ssmcp',
    '/store',
    '/store/products/relay-pack?variant_id=pack-2&quantity=3#purchase',
    '/store/products/wallet-topup?topup_amount=12',
    '/wallet?topup_amount=15',
    '/store/orders?order=receipt-1',
  ]) {
    assert.equal(relayAuthTarget(href, origin), href)
  }
  assert.equal(
    relayAuthTarget('/ssmcp-preview', origin, '/ssmcp-preview'),
    '/ssmcp-preview'
  )
  assert.equal(relayAuthTarget('/store/admin', origin), '/ssmcp')
  assert.equal(relayAuthTarget('//elsewhere.test/store', origin), '/ssmcp')
})

test('pickup login returns to orders without copying a private pickup link', () => {
  assert.equal(
    relayAuthTarget('/store/claim/fixture.token?item=1#pickup', origin),
    '/store/orders'
  )
})

test('old wallet links prefill only one plain amount without issuing a payment', () => {
  assert.deepEqual(relayWalletRedirect('/wallet', '?topup_amount=12'), {
    to: '/store/products/$productId',
    params: { productId: 'wallet-topup' },
    search: { topup_amount: 12 },
    replace: true,
  })
  for (const search of [
    '?topup_amount=0',
    '?topup_amount=1e3',
    '?topup_amount=2.50',
    '?topup_amount=1000001',
    '?topup_amount=10&topup_amount=20',
    '?pay=return&topup_amount=12',
    '?pay=cancel&topup_amount=12&show_history=true',
  ]) {
    assert.deepEqual(relayWalletRedirect('/wallet', search), {
      to: '/store/products/$productId',
      params: { productId: 'wallet-topup' },
      search: undefined,
      replace: true,
    })
  }
})

test('payment callbacks ignore amounts and billing resumes the saved receipt', () => {
  assert.deepEqual(
    relayWalletRedirect('/store/payment', '?topup_amount=2&order_id=other'),
    {
      to: '/store/products/$productId',
      params: { productId: 'wallet-topup' },
      search: undefined,
      replace: true,
    }
  )
  assert.deepEqual(relayWalletRedirect('/wallet', '?show_history=true'), {
    to: '/store/orders',
    replace: true,
  })
})
