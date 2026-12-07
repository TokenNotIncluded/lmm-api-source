/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { createInstance } from 'i18next'

import { gitStoreTranslations, registerGitStoreTranslations } from './i18n'

test('Git Store adds complete translations and preserves fee-consent placeholders in seven locales', async () => {
  const keys = Object.keys(gitStoreTranslations.en).sort()
  assert.deepEqual(Object.keys(gitStoreTranslations).sort(), ['en', 'fr', 'ja', 'ru', 'vi', 'zh-CN', 'zh-TW'])
  const placeholders = (value: string) => [...value.matchAll(/{{\s*([^},\s]+)[^}]*}}/g)].map((match) => match[1]).sort()
  for (const [language, values] of Object.entries(gitStoreTranslations)) {
    assert.deepEqual(Object.keys(values).sort(), keys)
    for (const key of keys) {
      const value = (values as Record<string, string>)[key]
      assert.ok(value.trim())
      assert.deepEqual(placeholders(value), placeholders(key), `${language}: ${key}`)
    }
    const instance = createInstance()
    await instance.init({ lng: language, fallbackLng: 'en' })
    registerGitStoreTranslations(instance)
    assert.equal(instance.t('Redeem and collect'), values['Redeem and collect'])
  }
})
