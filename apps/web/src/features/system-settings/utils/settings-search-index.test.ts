/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  countSettingsEntries,
  searchSettings,
  type SettingsSearchableGroup,
} from './settings-search-index'

const group = '身份验证'
const provider = {
  group,
  section: '自定义登录',
  url: '/system-settings/auth/custom-oauth',
  keywords: ['oidc', 'sso'],
}
const users = {
  group,
  section: '用户管理',
  url: '/users',
  keywords: ['account'],
}
const index: SettingsSearchableGroup[] = [
  { ...provider, section: group, entries: [provider, users] },
]

test('search combines localized titles, full-width input and aliases per entry', () => {
  assert.deepEqual(searchSettings(index, ' 身份验证   ＳＳＯ ')[0]?.entries, [
    provider,
  ])
  assert.deepEqual(searchSettings(index, '登录 oauth')[0]?.entries, [provider])
  assert.deepEqual(searchSettings(index, '用户 oidc'), [])
  assert.equal(countSettingsEntries(searchSettings(index, '身份')), 2)
  assert.equal(searchSettings(index, '　 '), index)
})

test('phrase matches take priority over individual word matches', () => {
  const exact = { ...users, section: 'Account OIDC' }
  const partial = { ...provider, keywords: ['oidc', 'account'] }
  const candidates = [{ ...index[0], entries: [partial, exact] }]
  assert.deepEqual(searchSettings(candidates, 'account oidc')[0]?.entries, [
    exact,
    partial,
  ])
})
