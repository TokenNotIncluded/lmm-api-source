/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { isRedirect, type SearchSchemaInput } from '@tanstack/react-router'

import { Route as ProductRoute } from '@/routes/store/products/$productId'

import { Route } from './index'

async function walletRedirect(
  values: Record<string, unknown>,
  hash = '',
  searchStr = ''
) {
  const validator = Route.options.validateSearch
  assert.ok(validator && 'parse' in validator)
  const search = validator.parse(values)
  try {
    await Route.options.beforeLoad?.({
      search,
      location: { hash, searchStr, pathname: '/wallet' },
    } as never)
  } catch (error) {
    assert.ok(isRedirect(error))
    assert.equal(error.options.replace, true)
    return error.options
  }
}

test('balance, history and unrelated wallet links stay on the wallet', async () => {
  assert.equal(await walletRedirect({}), undefined)
  assert.equal(await walletRedirect({ tab: 'history' }), undefined)
  assert.equal(
    await walletRedirect({ show_history: true, topup_amount: 1 }),
    undefined
  )
})

test('legacy amount links prefill only a validated amount on the credit product', async () => {
  const result = await walletRedirect({ topup_amount: '25', method: 'balance' })
  assert.equal(result?.to, '/store/products/$productId')
  assert.deepEqual(result?.params, { productId: 'wallet-topup' })
  assert.deepEqual(result?.search, { topup_amount: 25 })
  const validate = ProductRoute.options.validateSearch
  assert.ok(typeof validate === 'function')
  const productAmount = (topup_amount: unknown) => {
    const parsed: unknown = validate({ topup_amount } as SearchSchemaInput & {
      topup_amount: unknown
    })
    assert.ok(parsed && typeof parsed === 'object' && 'topup_amount' in parsed)
    return parsed.topup_amount
  }
  assert.equal(productAmount('25'), 25)
  assert.equal(
    await walletRedirect({ topup_amount: 1000 }, '', '?topup_amount=1e3'),
    undefined
  )
  assert.equal(
    await walletRedirect(
      { topup_amount: 25 },
      '',
      '?topup_amount=25&topup_amount=25'
    ),
    undefined
  )
  for (const topup_amount of [-5, '1.5', '1e8', '1000001', ['1', '2']]) {
    assert.equal(await walletRedirect({ topup_amount }), undefined)
    assert.equal(productAmount(topup_amount), undefined)
  }
})

test('legacy top-up links open the catalogue without forwarding payment input', async () => {
  for (const [search, hash] of [
    [{ tab: 'recharge' }, ''],
    [{ tab: 'topup' }, ''],
    [{}, 'wallet-checkout'],
  ] as const) {
    const result = await walletRedirect(search, hash)
    assert.equal(result?.to, '/store')
    assert.equal(result?.search, undefined)
  }
})

test('payment returns open the credit product without trusting URL amounts', async () => {
  for (const pay of ['return', 'cancel']) {
    const result = await walletRedirect({ pay, topup_amount: 100 })
    assert.equal(result?.to, '/store/products/$productId')
    assert.deepEqual(result?.params, { productId: 'wallet-topup' })
    assert.equal(result?.search, undefined)
  }
})
