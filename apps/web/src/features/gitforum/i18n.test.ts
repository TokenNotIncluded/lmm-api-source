/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { createInstance } from 'i18next'

import { gitForumTranslations, registerGitForumTranslations } from './i18n'

test('GitForum messages and placeholders are complete in all seven languages', () => {
  const keys = Object.keys(gitForumTranslations.en).sort()
  assert.deepEqual(Object.keys(gitForumTranslations).sort(), [
    'en',
    'fr',
    'ja',
    'ru',
    'vi',
    'zh-CN',
    'zh-TW',
  ])
  for (const [language, messages] of Object.entries(gitForumTranslations)) {
    assert.deepEqual(Object.keys(messages).sort(), keys)
    for (const key of keys) {
      const value = messages[key as keyof typeof messages]
      assert.ok(value.trim(), `${language}: ${key}`)
      assert.deepEqual(
        [...value.matchAll(/{{(\w+)}}/g)].map((match) => match[1]).sort(),
        [...key.matchAll(/{{(\w+)}}/g)].map((match) => match[1]).sort()
      )
    }
  }
})

test('GitForum registers translations for each initialized i18next instance', async () => {
  for (const [language, expected] of [
    ['zh-CN', '提交帖子'],
    ['zh-TW', '提交貼文'],
  ]) {
    const instance = createInstance()
    await instance.init({ lng: language, fallbackLng: 'en' })
    registerGitForumTranslations(instance)
    registerGitForumTranslations(instance)
    assert.equal(instance.t('Submit post'), expected)
    assert.equal(
      instance.t('Close as completed'),
      language === 'zh-CN' ? '标记为已完成并关闭' : '標記為已完成並關閉'
    )
    assert.equal(
      instance.t('Delete post'),
      language === 'zh-CN' ? '删除帖子' : '刪除貼文'
    )
  }
})
