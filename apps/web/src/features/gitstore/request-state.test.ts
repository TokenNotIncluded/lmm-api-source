/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { checkoutURL, creditAmount, loadPending, savePending, stockItems } from './request-state'
import type { Product, Quote } from './types'

const product: Product = { id: 'product-one', owner_id: 23, title: 'Synthetic product', description: '', kind: 'code', price: { amount: 100, unit: 'credits' }, payment_methods: ['balance', 'seller_epay'], published: true, available: 2 }
const quote: Quote = { product_id: product.id, quantity: 1, payment_method: 'balance', subtotal: product.price, total: product.price, fee: { amount: 5, unit: 'credits' }, seller_net: { amount: 95, unit: 'credits' }, quote_id: 'signed-quote', expires_at: 2000 }

test('money input does not silently convert decimals or unsafe integers, and finite codes cannot duplicate', () => {
  assert.equal(creditAmount('0'), 0)
  assert.equal(creditAmount('100'), 100)
  for (const value of ['1.5', '-1', '1e3', '', '9007199254740992']) assert.equal(creditAmount(value), null)
  assert.deepEqual(stockItems('one\r\ntwo\n'), ['one', 'two'])
  assert.equal(stockItems('one\none'), null)
  assert.equal(stockItems(' \n'), null)
  assert.equal(checkoutURL('javascript:alert(1)'), null)
  assert.equal(checkoutURL('https://username:password@example.test/'), null)
  assert.equal(checkoutURL('https://payments.example.test/checkout'), 'https://payments.example.test/checkout')
})

test('unknown redemption keeps only its request key and is isolated from other accounts and sessions', () => {
  const before = Object.getOwnPropertyDescriptor(globalThis, 'sessionStorage')
  const records = new Map<string, string>()
  Object.defineProperty(globalThis, 'sessionStorage', { configurable: true, value: { getItem: (key: string) => records.get(key) ?? null, setItem: (key: string, value: string) => records.set(key, value), removeItem: (key: string) => records.delete(key) } })
  try {
    const scope = { userId: 17, sessionId: 'first-session' }
    const request = { kind: 'redeem' as const, request_key: '00000000-0000-4000-8000-000000000001' }
    savePending(scope, request)
    assert.deepEqual(loadPending(scope), request)
    assert.equal(loadPending({ ...scope, userId: 18 }), null)
    assert.equal(loadPending({ ...scope, sessionId: 'second-session' }), null)
    assert.deepEqual(Object.keys(JSON.parse([...records.values()][0])).sort(), ['kind', 'request_key'])
    // An expired pre-retirement quote is never submitted again, but its persisted key
    // remains readable so the archive can find an already-created order.
    const oldOrder = {
      kind: 'order' as const,
      request_key: request.request_key,
      order: {
        product_id: product.id, quantity: 1, payment_method: 'balance',
        quote_id: quote.quote_id, request_key: request.request_key,
      },
      quote,
    }
    savePending(scope, oldOrder)
    assert.deepEqual(loadPending(scope), oldOrder)
    assert.equal(loadPending({ ...scope, userId: 18 }), null)
    savePending(scope, null)
    assert.equal(loadPending(scope), null)
  } finally {
    if (before) Object.defineProperty(globalThis, 'sessionStorage', before)
    else Reflect.deleteProperty(globalThis, 'sessionStorage')
  }
})
