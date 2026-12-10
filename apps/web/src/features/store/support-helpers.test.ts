/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  parseSupportSearch,
  storeSupportHref,
  supportMessageAttempt,
} from './support-helpers'

test('support search rejects invalid IDs and unrecognized roles', () => {
  assert.deepEqual(
    parseSupportSearch({
      role: 'admin',
      tab: 'delete',
      order: 'a?token=secret',
      conversation: '../another',
      product: 'x'.repeat(37),
    }),
    {
      role: 'buyer',
      tab: 'messages',
      order: undefined,
      conversation: undefined,
      product: undefined,
    }
  )
  assert.equal(
    parseSupportSearch({
      order: 'valid-order-12',
      role: 'seller',
      tab: 'customers',
    }).order,
    'valid-order-12'
  )
  assert.equal(
    storeSupportHref({ order: 'order-1', role: 'seller' }),
    '/store/support?order=order-1&role=seller'
  )
})

test('lost-response retries retain their key but changed messages do not', () => {
  const first = supportMessageAttempt({ text: ' hello ' }, () => 'first-key')
  assert.deepEqual(first, { body: 'hello', key: 'first-key' })
  assert.equal(
    supportMessageAttempt({ text: 'hello', attempt: first }, () => 'unused'),
    first
  )
  assert.deepEqual(
    supportMessageAttempt(
      { text: 'changed', attempt: first },
      () => 'next-key'
    ),
    { body: 'changed', key: 'next-key' }
  )
  assert.throws(() => supportMessageAttempt({ text: ' ' }))
  assert.throws(() => supportMessageAttempt({ text: '字'.repeat(4001) }))
})

test('message links retain full SHA-256 conversation identifiers', () => {
  const conversation = 'a4'.repeat(32)
  assert.equal(parseSupportSearch({ conversation }).conversation, conversation)
  assert.equal(
    parseSupportSearch({ conversation: conversation + 'b' }).conversation,
    undefined
  )
})
