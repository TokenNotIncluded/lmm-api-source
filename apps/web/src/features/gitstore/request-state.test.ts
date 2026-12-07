/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { checkoutURL, creditAmount, currentQuote, loadPending, savePending, stockItems } from './request-state'
import type { Product, Quote } from './types'

const product: Product = { id: 'product-one', owner_id: 23, title: 'Synthetic product', description: '', kind: 'code', price: { amount: 100, unit: 'credits' }, payment_methods: ['balance', 'seller_epay'], published: true, available: 2 }
const quote: Quote = { product_id: product.id, quantity: 1, payment_method: 'balance', subtotal: product.price, total: product.price, fee: { amount: 5, unit: 'credits' }, seller_net: { amount: 95, unit: 'credits' }, quote_id: 'signed-quote', expires_at: 2000 }

test('a purchase confirmation is tied to the quoted product, quantity, method, time, and safe money', () => {
  assert.equal(currentQuote(quote, product, 1, 'balance', 1000_000), true)
  assert.equal(currentQuote(quote, { ...product, id: 'different' }, 1, 'balance', 1000_000), false)
  assert.equal(currentQuote(quote, product, 2, 'balance', 1000_000), false)
  assert.equal(currentQuote(quote, product, 1, 'seller_epay', 1000_000), false)
  assert.equal(currentQuote(quote, product, 1, 'balance', 2000_000), false)
  assert.equal(currentQuote({ ...quote, fee: { amount: Number.MAX_SAFE_INTEGER + 1, unit: 'credits' } }, product, 1, 'balance', 1000_000), false)
  const external = { ...quote, payment_method: 'seller_epay' }
  assert.equal(currentQuote(external, product, 1, 'seller_epay', 1000_000), false)
  assert.equal(currentQuote({ ...external, provider_amount_minor: 20, provider_currency: 'CNY' }, product, 1, 'seller_epay', 1000_000), true)
})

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
    savePending(scope, null)
    assert.equal(loadPending(scope), null)
  } finally {
    if (before) Object.defineProperty(globalThis, 'sessionStorage', before)
    else Reflect.deleteProperty(globalThis, 'sessionStorage')
  }
})
