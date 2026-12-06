/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { describe, it } from 'node:test'

import {
  canOpenConfiguration,
  configurationOwner,
  legacyPluginPanel,
} from './configuration'

describe('plugin configuration links', () => {
  for (const [path, hash, panel, plugin] of [
    ['/system-settings/billing/checkin', '', 'checkins', 'checkins'],
    ['/system-settings/operations/hero-sms/', '', 'hero-sms', 'hero-sms'],
    ['/system-settings/operations/scripts', '', 'operations', 'operations'],
    ['/system-settings/site/rss', '', 'rss', 'operations'],
    [
      '/system-settings/site/ai-directory-ads',
      '',
      'directory-ads',
      'community',
    ],
    ['/system-settings/site/ai-directory', '', 'community', 'community'],
    [
      '/system-settings/site/header-navigation',
      '',
      'header-navigation',
      'community',
    ],
    ['/system-settings/billing/payment', '#merchant-store', 'store', 'store'],
    ['/system-settings/billing/payment/', 'merchant-store', 'store', 'store'],
  ]) {
    it(`opens the published owner for ${path} ${hash}`, () => {
      assert.equal(legacyPluginPanel(path, hash), panel)
      assert.equal(configurationOwner(panel), plugin)
    })
  }
  for (const hash of ['', 'stripe', 'merchant-store-other']) {
    it(`keeps the payment anchor ${hash} in Core`, () => {
      assert.equal(
        legacyPluginPanel('/system-settings/billing/payment', hash),
        undefined
      )
    })
  }
  it('routes both markets to a shared editor while keeping owner settings protected', () => {
    assert.equal(
      legacyPluginPanel('/system-settings/security/market-ai-review/'),
      'toolmarket'
    )
    assert.equal(configurationOwner('store-review'), 'store')
    assert.equal(configurationOwner('toolmarket'), 'toolmarket')
    assert.equal(canOpenConfiguration('store-review', false), true)
    assert.equal(canOpenConfiguration('toolmarket', false), true)
    assert.equal(canOpenConfiguration('payments', false), false)
    assert.equal(canOpenConfiguration('payments', true), false)
  })
  it('retains the old root-only boundary for new plugin editors', () => {
    for (const panel of [
      'rss',
      'checkins',
      'hero-sms',
      'community',
      'store',
      'directory-ads',
      'header-navigation',
    ]) {
      assert.equal(canOpenConfiguration(panel, false), false)
      assert.equal(canOpenConfiguration(panel, true), true)
    }
    for (const panel of ['operations', 'acquisition']) {
      assert.equal(canOpenConfiguration(panel, false), true)
    }
  })
  it('does not resolve retired assistant configuration for any administrator', async () => {
    const { getSettingsBoundary, canReadSystemSettingsPath } =
      await import('@/lib/system-settings-access')
    assert.equal(configurationOwner('assistant'), undefined)
    for (const root of [false, true]) {
      assert.equal(canOpenConfiguration('assistant', root), false)
    }
    for (const path of [
      '/system-settings/content/assistant',
      '/system-settings/content/assistant/',
    ]) {
      assert.equal(legacyPluginPanel(path), undefined)
      assert.equal(getSettingsBoundary(path), undefined)
      for (const role of [10, 100]) {
        assert.equal(canReadSystemSettingsPath(role, path), false)
      }
    }
  })
  it('rejects unregistered configuration and prototype keys', () => {
    for (const input of [
      undefined,
      [],
      {},
      '',
      'toString',
      '__proto__',
      'unknown',
    ]) {
      assert.equal(canOpenConfiguration(input, true), false)
    }
  })
})

it('legacy administrative pricing URLs retain the workspace and owner access', async () => {
  const { getSettingsBoundary, canReadSystemSettingsPath } =
    await import('@/lib/system-settings-access')
  for (const [legacy, target] of [
    ['model-pricing', '/admin/pricing'],
    ['router-pricing', '/admin/pricing?workspace=router'],
    ['group-pricing', '/admin/pricing?workspace=groups'],
  ]) {
    assert.equal(
      getSettingsBoundary('/system-settings/billing/' + legacy)?.canonical,
      target
    )
    assert.equal(canReadSystemSettingsPath(100, target), true)
    assert.equal(canReadSystemSettingsPath(10, target), false)
  }
})
