/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.
*/

import assert from 'node:assert/strict'
import { describe, test } from 'node:test'

import type { TFunction } from 'i18next'

import {
  createIPAccessRoutingSchema,
  createRegionRoutingRules,
  DEFAULT_IP_ACCESS_ROUTING_RULES,
  hasChinaSsmcpEdition,
  setChinaSsmcpEdition,
} from './ip-access-routing-config'

const t = ((key: string) => key) as TFunction

describe('IP access routing settings', () => {
  test('the default policy keeps the full site available', () => {
    assert.equal(DEFAULT_IP_ACCESS_ROUTING_RULES, 'fallback: direct')
  })

  test('the switch adds and removes the SSMCP edition without changing other rules', () => {
    const original =
      'routing {\n  ip(203.0.113.1) -> direct\n  fallback: direct\n}'
    const enabled = setChinaSsmcpEdition(original, true)
    assert.equal(
      enabled,
      'routing {\n  ip(203.0.113.1) -> direct\nip(geoip:CN) -> ssmcp-only\n  fallback: direct\n}'
    )
    assert.equal(hasChinaSsmcpEdition(enabled), true)
    assert.equal(setChinaSsmcpEdition(enabled, true), enabled)
    assert.equal(setChinaSsmcpEdition(enabled, false), original)
    assert.equal(
      setChinaSsmcpEdition('dip(geoip:cn) -> ssmcp-only # current', false),
      'fallback: direct'
    )
  })

  test('requires a bounded non-empty rule source before server validation', () => {
    const schema = createIPAccessRoutingSchema(t)
    assert.equal(
      schema.safeParse({
        IPAccessRoutingRules: DEFAULT_IP_ACCESS_ROUTING_RULES,
      }).success,
      true
    )
    assert.equal(
      schema.safeParse({ IPAccessRoutingRules: '   ' }).success,
      false
    )
    assert.equal(
      schema.safeParse({ IPAccessRoutingRules: 'x'.repeat(16 * 1024 + 1) })
        .success,
      false
    )
    assert.equal(
      schema.safeParse({ IPAccessRoutingRules: '中'.repeat(6000) }).success,
      false
    )
  })
})

describe('region rule builder', () => {
  test('block mode preserves access from unmatched regions and sets unknown behavior', () => {
    assert.equal(
      createRegionRoutingRules('cn, jp, CN', 'block', 'direct'),
      'unknown-country: direct\nip(geoip:CN, geoip:JP) -> reject\nfallback: direct'
    )
  })
  test('allow-only mode explicitly rejects other regions', () => {
    assert.equal(
      createRegionRoutingRules('US\nCA', 'allow', 'reject'),
      'unknown-country: reject\nip(geoip:US, geoip:CA) -> direct\nfallback: reject'
    )
  })
  test('invalid country inputs cannot inject arbitrary routing rules', () => {
    assert.equal(createRegionRoutingRules('', 'block', 'reject'), null)
    assert.equal(createRegionRoutingRules('USA', 'block', 'reject'), null)
    assert.equal(
      createRegionRoutingRules('CN) -> direct', 'block', 'reject'),
      null
    )
  })
})
