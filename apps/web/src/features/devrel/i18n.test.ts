/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { createInstance } from 'i18next'
import { devRelEnglish, devRelLocales, devRelResources, registerDevRelTranslations } from './i18n'

function placeholders(text: string): string[] {
  return [...text.matchAll(/\{\{\s*([\w]+)\s*\}\}/g)].map((match) => match[1]).sort()
}

test('all seven application languages have complete DevRel messages and matching placeholders', () => {
  assert.deepEqual([...devRelLocales].sort(), ['en', 'fr', 'ja', 'ru', 'vi', 'zh-CN', 'zh-TW'].sort())
  const keys = Object.keys(devRelEnglish).sort()
  for (const key of keys as (keyof typeof devRelEnglish)[]) {
    assert.equal(devRelEnglish[key], key, 'translation keys must be their English source text')
  }
  for (const locale of devRelLocales) {
    const messages = devRelResources[locale]
    assert.deepEqual(Object.keys(messages).sort(), keys, `${locale}: translation keys`)
    for (const key of keys as (keyof typeof devRelEnglish)[]) {
      assert.ok(messages[key].trim(), `${locale}.${key}: empty message`)
      assert.deepEqual(placeholders(messages[key]), placeholders(devRelEnglish[key]), `${locale}.${key}: interpolation`)
    }
  }
})

test('feature translations register once without changing shared application messages', async () => {
  const instance = createInstance()
  await instance.init({ lng: 'zh-CN', fallbackLng: 'en', resources: { en: { translation: { 'Shared title': 'Shared title' } } } })
  registerDevRelTranslations(instance)
  registerDevRelTranslations(instance)
  assert.equal(instance.t('Shared title', { lng: 'en', ns: 'translation' }), 'Shared title')
  assert.equal(instance.t('Search', { ns: 'devrel' }), '搜索')
  assert.equal(instance.t('{{total}} indexed', { ns: 'devrel', total: '1,234' }), '已索引 1,234 个账号')
  for (const locale of devRelLocales) {
    assert.ok(instance.hasResourceBundle(locale, 'devrel'))
    assert.equal(instance.t('The index was updated. Your filters are preserved; showing the first batch.', { lng: locale, ns: 'devrel' }), devRelResources[locale]['The index was updated. Your filters are preserved; showing the first batch.'])
  }
})

test('registration before i18next initialization waits for the resource store', async () => {
  const instance = createInstance()
  registerDevRelTranslations(instance)
  registerDevRelTranslations(instance)
  await instance.init({ lng: 'ja', fallbackLng: 'en', resources: {} })
  assert.equal(instance.t('Search', { ns: 'devrel' }), '検索')
})

