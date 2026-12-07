/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { createInstance } from 'i18next'

import { profileAgeTranslations, registerProfileAgeTranslations } from './age-i18n'

test('public key text registers all seven locales for each i18n instance', async () => {
  const keys = Object.keys(profileAgeTranslations.en).sort()
  assert.deepEqual(Object.keys(profileAgeTranslations).sort(), ['en', 'fr', 'ja', 'ru', 'vi', 'zh-CN', 'zh-TW'])
  for (const values of Object.values(profileAgeTranslations)) {
    assert.deepEqual(Object.keys(values).sort(), keys)
    for (const value of Object.values(values)) assert.ok(value.trim())
  }
  for (const language of ['zh-CN', 'zh-TW'] as const) {
    const instance = createInstance()
    await instance.init({ lng: language, fallbackLng: 'en' })
    registerProfileAgeTranslations(instance)
    assert.equal(instance.t('Copy public key'), profileAgeTranslations[language]['Copy public key'])
  }
})
