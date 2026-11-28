/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { afterEach, test } from 'node:test'

import { api } from '@/lib/api'
import { useAuthStore } from '@/stores/auth-store'

import {
  assertNativeIntegers,
  changeNativeKey,
  copyNativeChannel,
  getNativeConfiguration,
  getNativeKeys,
  nativeRequest,
  parseNativeDocument,
  readNativeRoutingScope,
  stringifyNativeDocument,
  updateNativeChannels,
} from './native-api'

const adapter = api.defaults.adapter
const previous = useAuthStore.getState().auth
function login(sid = 'synthetic-channel-administration') {
  useAuthStore.getState().auth.setBundle({
    access_token: 'synthetic-channel-session-token',
    token_type: 'Bearer',
    access_expires_at: 2_000_000_000,
    user: { id: 501, role: 10, username: 'synthetic-admin' },
    session: {
      sid,
      current: true,
      login_method: 'password',
      ip: '127.0.0.1',
      user_agent: 'synthetic',
      created_at: 1,
      last_active_at: 1,
      expires_at: 2_000_000_000,
    },
  })
  const scope = readNativeRoutingScope()
  assert.ok(scope)
  return scope
}
afterEach(() => {
  api.defaults.adapter = adapter
  useAuthStore.setState({ auth: previous })
})

test('batch configuration uses one versioned write and rejects mismatched or duplicate receipts', async () => {
  const scope = login()
  let count = 2
  let calls = 0
  api.defaults.adapter = async (config) => {
    calls += 1
    assert.equal(config.method, 'put')
    assert.equal(
      config.url,
      '/core/v1/admin/routing/channels/batch/configuration'
    )
    assert.deepEqual(JSON.parse(config.data), {
      expected_version: { routing: 1, pricing: 1 },
      ids: [1, 2],
      patch: { priority: 0, weight: 0, tag: '' },
    })
    return {
      config,
      status: 200,
      statusText: 'OK',
      headers: {},
      data: {
        success: true,
        data: {
          version: { routing: 2, pricing: 1 },
          updated: count,
          target_count: 3,
        },
      },
    }
  }
  const result = await updateNativeChannels(
    scope,
    { routing: 1, pricing: 1 },
    [1, 2],
    { priority: 0, weight: 0, tag: '' }
  )
  assert.equal(result.target_count, 3)
  count = 1
  await assert.rejects(
    updateNativeChannels(scope, { routing: 1, pricing: 1 }, [1, 2], {
      priority: 0,
      weight: 0,
      tag: '',
    }),
    /unknown/
  )
  await assert.rejects(
    updateNativeChannels(scope, { routing: 1, pricing: 1 }, [1, 1], {
      enabled: true,
    }),
    /Duplicate/
  )
  assert.equal(calls, 2)
})

test('multiple key import checks its atomic receipt and never accepts duplicate plaintext', async () => {
  const scope = login()
  let imported = 2
  let calls = 0
  const operation = {
    operation: 'add_many' as const,
    polling: true,
    keys: [
      { label: 'First', secret: 'synthetic-first' },
      { label: 'Second', secret: 'synthetic-second' },
    ],
  }
  api.defaults.adapter = async (config) => {
    calls += 1
    assert.equal(config.url, '/core/v1/admin/routing/channels/1/keys')
    assert.deepEqual(JSON.parse(config.data), {
      expected_version: { routing: 1, pricing: 1 },
      ...operation,
    })
    return {
      config,
      status: 200,
      statusText: 'OK',
      headers: {},
      data: {
        success: true,
        data: {
          version: { routing: 2, pricing: 1 },
          reference: { id: 7, revision: 1 },
          imported_count: imported,
        },
      },
    }
  }
  assert.equal(
    (await changeNativeKey(scope, 1, { routing: 1, pricing: 1 }, operation))
      .imported_count,
    2
  )
  imported = 1
  await assert.rejects(
    changeNativeKey(scope, 1, { routing: 1, pricing: 1 }, operation),
    /unknown/
  )
  await assert.rejects(
    changeNativeKey(
      scope,
      1,
      { routing: 1, pricing: 1 },
      { ...operation, keys: [operation.keys[0], operation.keys[0]] }
    ),
    /different keys/
  )
  assert.equal(calls, 2)
})

test('native configuration retains channel tags and target protocol admission on readback', async () => {
  const scope = login()
  const target = {
    id: 1,
    upstream_id: 1,
    upstream_model: 'model-a',
    enabled: true,
    priority: 0,
    weight: 1,
    speeds: ['standard'],
    client_protocols: ['anthropic_messages'],
    payload: 'adapt',
    timeout_ms: 5000,
  }
  api.defaults.adapter = async (config) => ({
    config,
    status: 200,
    statusText: 'OK',
    headers: {},
    data: {
      success: true,
      data: {
        version: { routing: 4, pricing: 3 },
        model_limits: { total_timeout_ms: 120_000 },
        routing: {
          version: 4,
          upstreams: [
            {
              id: 1,
              endpoint: 'https://provider.example/',
              protocol: 'openai_chat',
              credential: { id: 1, revision: 1 },
              enabled: true,
            },
          ],
          routes: [
            {
              id: 1,
              model: 'model-a',
              group: 'default',
              enabled: true,
              speeds: ['standard'],
              targets: [target],
              failover: {
                max_attempts: 1,
                retry_on: [],
                allow_replay_after_send: false,
              },
            },
          ],
          groups: [{ name: 'default', enabled: true }],
          aliases: [],
        },
        prices: { version: 3, rules: [] },
        bindings: {
          names: { '1': 'Primary' },
          tags: { '1': 'Vision' },
          key_pools: {
            '1': {
              polling: true,
              disabled: [{ id: 8, revision: 1 }],
            },
          },
          contexts: [],
          vendors: {},
          models: {},
          discoveries: {},
          price_drafts: {},
        },
        secret_storage_enabled: true,
      },
    },
  })
  const configuration = await getNativeConfiguration(scope)
  assert.deepEqual(configuration.model_limits, { total_timeout_ms: 120_000 })
  assert.deepEqual(configuration.bindings.tags, { '1': 'Vision' })
  assert.deepEqual(configuration.bindings.key_pools, {
    '1': { polling: true, disabled: [{ id: 8, revision: 1 }] },
  })
  assert.deepEqual(configuration.routing.routes[0]?.targets[0], target)
})

test('native key polling reads enabled states and writes exact reference CAS without replay', async () => {
  const scope = login()
  const expected = { routing: 4, pricing: 3 }
  const secondary = { id: 8, revision: 1 }
  let calls = 0
  api.defaults.adapter = async (config) => {
    calls++
    assert.equal(config.skipAuthRefresh, config.method !== 'get')
    if (config.method === 'get') {
      assert.equal(config.url, '/core/v1/admin/routing/channels/1/keys')
      return {
        config,
        headers: {},
        status: 200,
        statusText: 'OK',
        data: {
          success: true,
          data: {
            version: expected,
            active_reference: { id: 7, revision: 1 },
            polling: true,
            keys: [
              {
                reference: secondary,
                label: 'Secondary',
                created_at: '2026-11-12T00:00:00Z',
                enabled: false,
              },
            ],
            plaintext_available: false,
          },
        },
      }
    }
    assert.equal(config.method, 'post')
    assert.deepEqual(JSON.parse(String(config.data)), {
      expected_version: expected,
      operation: 'set_enabled',
      reference: secondary,
      enabled: true,
    })
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: {
        success: true,
        data: {
          version: { routing: 5, pricing: 3 },
          reference: secondary,
        },
      },
    }
  }
  const keys = await getNativeKeys(scope, 1)
  assert.equal(keys.polling, true)
  assert.equal(keys.keys[0]?.enabled, false)
  await changeNativeKey(scope, 1, keys.version, {
    operation: 'set_enabled',
    reference: secondary,
    enabled: true,
  })
  assert.equal(calls, 2)
})

test('native routing rejects rounded identifiers and monetary integers before dispatch', async () => {
  const scope = login()
  let calls = 0
  api.defaults.adapter = async () => {
    calls++
    throw new Error('must not dispatch')
  }
  for (const value of [9_007_199_254_740_992, 1.5, Number.NaN, Infinity]) {
    assert.throws(
      () => assertNativeIntegers({ rules: [{ id: value }] }),
      /safely/
    )
    await assert.rejects(
      nativeRequest(scope, 'PUT', '/core/v1/admin/routing/prices', {
        expected_version: { routing: 1, pricing: 1 },
        rates: { input: value },
      }),
      /safely/
    )
  }
  assert.throws(() => parseNativeDocument('{"id":9007199254740993}'), /safely/)
  assert.throws(() => parseNativeDocument('[]'), /object/)
  assert.equal(calls, 0)
})

function exactTariffDocument(numerator: string) {
  return `{"prices":{"version":2,"rules":[{"id":1,"tiered":{"tiers":[{"rates":{"input":{"numerator":${
    numerator
  },"denominator":1000000000000000000}}}]}}]}}`
}

test('exact tariff u64 integers round-trip while rounded numbers, IDs and type substitutions stay rejected', () => {
  for (let index = 0; index < 20; index++) {
    const numerator = (9_007_199_254_740_993n + BigInt(index * 2)).toString()
    const raw = exactTariffDocument(numerator)
    const parsed = parseNativeDocument(raw)
    assert.equal(stringifyNativeDocument(parsed), raw)
    assert.equal(
      stringifyNativeDocument(
        parseNativeDocument(stringifyNativeDocument(parsed, 2))
      ),
      raw
    )
  }
  const maximum = exactTariffDocument('18446744073709551615')
  assert.equal(stringifyNativeDocument(parseNativeDocument(maximum)), maximum)
  for (const literal of [
    '18446744073709551616',
    '-9007199254740993',
    '9007199254740991.1',
    '1.5',
    '"9007199254740993"',
    'true',
    'null',
    '{"isLosslessNumber":true,"value":"9007199254740993"}',
  ]) {
    assert.throws(
      () => parseNativeDocument(exactTariffDocument(literal)),
      /safely/
    )
  }
  assert.throws(() => parseNativeDocument('{"id":9007199254740993}'), /safely/)
  assert.throws(
    () =>
      assertNativeIntegers(JSON.parse(exactTariffDocument('9007199254740993'))),
    /safely/
  )
})

test('native HTTP reads raw tariff integers and writes their exact JSON tokens with CAS and preview', async () => {
  const scope = login()
  const raw = exactTariffDocument('9007199254740993')
  const rawPrices = raw.slice('{"prices":'.length, -1)
  const calls: string[] = []
  api.defaults.adapter = async (config) => {
    calls.push(`${config.method} ${config.url}`)
    let response = `{"success":true,"data":${raw}}`
    if (config.method !== 'get') {
      assert.match(String(config.data), /"numerator":9007199254740993,/)
      assert.match(String(config.data), /"denominator":1000000000000000000/)
      assert.doesNotMatch(String(config.data), /9007199254740992/)
      assert.equal(config.headers.getContentType(), 'application/json')
      assert.equal(config.skipAuthRefresh, true)
      assert.deepEqual(
        parseNativeDocument(String(config.data)).expected_version,
        {
          routing: 1,
          pricing: 1,
        }
      )
      response = config.url?.endsWith('/preview')
        ? `{"success":true,"data":{"after":${
            rawPrices
          },"confirmation_digest":"${'a'.repeat(64)}"}}`
        : '{"success":true,"data":{"version":{"routing":2,"pricing":2}}}'
    }
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: response,
    }
  }
  const received = await nativeRequest<Record<string, unknown>>(
    scope,
    'GET',
    '/core/v1/admin/routing/prices'
  )
  assert.equal(stringifyNativeDocument(received), raw)
  const body = {
    expected_version: { routing: 1, pricing: 1 },
    prices: received.prices,
  }
  const preview = await nativeRequest<{
    confirmation_digest: string
    after: unknown
  }>(scope, 'POST', '/core/v1/admin/routing/prices/preview', body)
  assert.equal(stringifyNativeDocument(preview.after), rawPrices)
  await nativeRequest(scope, 'PUT', '/core/v1/admin/routing/prices', {
    ...body,
    confirmation_digest: preview.confirmation_digest,
  })
  assert.deepEqual(calls, [
    'get /core/v1/admin/routing/prices',
    'post /core/v1/admin/routing/prices/preview',
    'put /core/v1/admin/routing/prices',
  ])
})

test('native publications keep exact version CAS, never refresh/replay and reject malformed success receipts', async () => {
  const scope = login()
  const body = { expected_version: { routing: 4, pricing: 3 }, enabled: false }
  let calls = 0
  api.defaults.adapter = async (config) => {
    calls++
    assert.equal(config.skipAuthRefresh, true)
    assert.deepEqual(config.authScope, {
      userId: 501,
      sessionId: scope.sessionId,
    })
    assert.deepEqual(JSON.parse(String(config.data)), body)
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: true, data: { version: { routing: 5, pricing: 3 } } },
    }
  }
  assert.deepEqual(
    await nativeRequest(scope, 'PUT', '/api/channel/1/status', body),
    { version: { routing: 5, pricing: 3 } }
  )
  assert.equal(calls, 1)
  for (const data of [
    { success: false, message: 'Denied', data: {} },
    { success: true, data: {} },
    { success: true, data: { version: { routing: 4, pricing: 3 } } },
  ]) {
    api.defaults.adapter = async (config) => ({
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data,
    })
    await assert.rejects(
      nativeRequest(scope, 'PUT', '/api/channel/1/status', body)
    )
  }
  calls = 0
  api.defaults.adapter = async () => {
    calls++
    throw new Error('commit acknowledgement lost')
  }
  await assert.rejects(
    nativeRequest(scope, 'PUT', '/api/channel/1/status', body),
    /acknowledgement lost/
  )
  assert.equal(calls, 1)
})

test('a changed administrator session cannot reuse a previous editor or accept a late private response', async () => {
  const scope = login()
  let calls = 0
  api.defaults.adapter = async (config) => {
    calls++
    login('replacement-admin-session')
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: true, data: { private: true } },
    }
  }
  await assert.rejects(
    nativeRequest(scope, 'GET', '/core/v1/admin/routing/configuration')
  )
  assert.equal(calls, 1)
  await assert.rejects(
    nativeRequest(scope, 'PUT', '/api/channel/1/status', {
      expected_version: { routing: 1, pricing: 1 },
      enabled: true,
    })
  )
  assert.equal(calls, 1)
})

test('native copy sends exact version, suffix and reset mode and validates the new identity and publication', async () => {
  const scope = login()
  const expected = { routing: 4, pricing: 3 }
  let calls = 0
  let receipt: unknown = { id: 9, version: { routing: 5, pricing: 3 } }
  let suffix = '_copy'
  let resetBalance = true
  api.defaults.adapter = async (config) => {
    calls++
    assert.equal(config.method, 'post')
    assert.equal(config.url, '/core/v1/admin/routing/channels/1/copy')
    assert.equal(config.skipAuthRefresh, true)
    assert.deepEqual(JSON.parse(String(config.data)), {
      expected_version: expected,
      suffix,
      ...(resetBalance ? {} : { reset_balance: false }),
    })
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: true, data: receipt },
    }
  }
  assert.deepEqual(await copyNativeChannel(scope, 1, expected, suffix), receipt)
  suffix = ''
  await copyNativeChannel(scope, 1, expected, suffix)
  resetBalance = false
  await copyNativeChannel(scope, 1, expected, suffix, resetBalance)
  for (const invalid of [
    {},
    { id: 0, version: { routing: 5, pricing: 3 } },
    { id: 1, version: { routing: 5, pricing: 3 } },
    { id: 1.5, version: { routing: 5, pricing: 3 } },
    { id: 9007199254740992, version: { routing: 5, pricing: 3 } },
    { id: 9, version: { routing: 4, pricing: 3 } },
    { id: 9, version: { routing: 5, pricing: 4 } },
  ]) {
    receipt = invalid
    await assert.rejects(
      copyNativeChannel(scope, 1, expected, suffix, resetBalance)
    )
  }
  assert.equal(calls, 10)
  const before = calls
  await assert.rejects(copyNativeChannel(scope, 0, expected, suffix))
  assert.equal(calls, before)
})

test('native copy does not replay a lost acknowledgement or accept a response after session drift', async () => {
  const scope = login()
  let calls = 0
  api.defaults.adapter = async () => {
    calls++
    throw new Error('copy acknowledgement lost')
  }
  await assert.rejects(
    copyNativeChannel(scope, 1, { routing: 1, pricing: 1 }, '_copy'),
    /acknowledgement lost/
  )
  assert.equal(calls, 1)
  api.defaults.adapter = async (config) => {
    calls++
    login('replacement-copy-session')
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: {
        success: true,
        data: { id: 9, version: { routing: 2, pricing: 1 } },
      },
    }
  }
  await assert.rejects(
    copyNativeChannel(scope, 1, { routing: 1, pricing: 1 }, '_copy')
  )
  assert.equal(calls, 2)
})

test('native channel usage keeps exact strings, server-default windows and session-scoped cancellation', async () => {
  const { getNativeChannelUsage } = await import('./native-api')
  const scope = login()
  const controller = new AbortController()
  const usage = {
    scope: 'native_channel_window',
    start_timestamp: 1_700_000_000,
    end_timestamp: 1_700_000_000 + 31 * 86400,
    gross_settled_credits: '9007199254740993',
    refunded_credits: '2',
    net_used_credits: '9007199254740991',
    settled_requests: '9007199254740993',
    pending_potential_requests: '4',
    unknown_provenance_requests: '5',
    credits_per_usd: '500000',
    historical_coverage: false,
  }
  let payload: unknown = usage
  let calls = 0
  api.defaults.adapter = async (config) => {
    calls++
    assert.equal(config.method, 'get')
    assert.equal(config.url, '/core/v1/admin/routing/channels/1/usage')
    assert.equal(config.signal, controller.signal)
    assert.equal(config.skipAuthRefresh, false)
    assert.deepEqual(config.authScope, {
      userId: 501,
      sessionId: scope.sessionId,
    })
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: true, data: payload },
    }
  }
  assert.deepEqual(
    await getNativeChannelUsage(scope, 1, controller.signal),
    usage
  )
  for (const invalid of [
    { ...usage, gross_settled_credits: 9007199254740992 },
    { ...usage, settled_requests: undefined },
    { ...usage, pending_potential_requests: null },
    { ...usage, net_used_credits: '1.5' },
    { ...usage, historical_coverage: true },
    { ...usage, scope: 'lifetime' },
    { ...usage, credits_per_usd: '3650000' },
    { ...usage, end_timestamp: usage.end_timestamp + 1 },
  ]) {
    payload = invalid
    await assert.rejects(getNativeChannelUsage(scope, 1, controller.signal))
  }
  const before = calls
  const stale = { ...scope, sessionId: 'old-session' }
  await assert.rejects(
    getNativeChannelUsage(stale, 1, controller.signal),
    /session changed/
  )
  assert.equal(calls, before)
})

test('provider observations preserve exact decimals and units, while probe writes require valid same-origin paths and CAS', async () => {
  const { getNativeChannelBalance, saveNativeBalanceProbe } =
    await import('./native-api')
  const scope = login()
  const version = { routing: 4, pricing: 3 }
  const observation = {
    balance: '9007199254740993.123456789',
    unit_label: 'provider points',
    balance_updated_time: null,
    kind: 'copied',
    recorded_at: 1_700_000_000,
    source_channel_id: 2,
  }
  let calls = 0
  let expectedProbe: unknown = {
    path: '/account/balance',
    json_pointer: '/a~1b/~0balance',
    unit_label: null,
  }
  api.defaults.adapter = async (config) => {
    calls++
    assert.equal(config.skipAuthRefresh, config.method !== 'get')
    if (config.method === 'get') {
      assert.equal(config.url, '/core/v1/admin/routing/channels/1/balance')
      return {
        config,
        headers: {},
        status: 200,
        statusText: 'OK',
        data: { success: true, data: observation },
      }
    }
    assert.equal(config.url, '/core/v1/admin/routing/channels/1/balance-config')
    assert.deepEqual(JSON.parse(String(config.data)), {
      expected_version: version,
      probe: expectedProbe,
    })
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: true, data: { version: { routing: 5, pricing: 3 } } },
    }
  }
  assert.deepEqual(await getNativeChannelBalance(scope, 1), observation)
  await saveNativeBalanceProbe(scope, 1, version, {
    path: '/account/balance',
    json_pointer: '/a~1b/~0balance',
    unit_label: null,
  })
  expectedProbe = null
  await saveNativeBalanceProbe(scope, 1, version, null)
  const before = calls
  for (const path of [
    'https://elsewhere.test/balance',
    '//elsewhere.test/balance',
    '/balance?token=secret',
    '/balance#fragment',
    '/\\elsewhere.test',
    '/bad path',
  ]) {
    await assert.rejects(
      saveNativeBalanceProbe(scope, 1, version, {
        path,
        json_pointer: '/balance',
        unit_label: null,
      })
    )
  }
  for (const json_pointer of ['', 'balance', '/bad~2escape', '/dangling~']) {
    await assert.rejects(
      saveNativeBalanceProbe(scope, 1, version, {
        path: '/balance',
        json_pointer,
        unit_label: null,
      })
    )
  }
  assert.equal(calls, before)
})

test('copied display counters keep nullable observations and unknown history without imposing the window contract on native totals', async () => {
  const { getNativeChannelCounters } = await import('./native-api')
  const scope = login()
  const counters = {
    balance: {
      balance: null,
      unit_label: null,
      balance_updated_time: null,
      kind: 'unknown',
      recorded_at: null,
      source_channel_id: null,
    },
    native: {
      scope: 'native_channel_totals',
      start_timestamp: 0,
      end_timestamp: 1_700_000_000,
      gross_settled_credits: '9007199254740993',
      refunded_credits: '1',
      net_used_credits: '9007199254740992',
      settled_requests: '1',
      pending_potential_requests: '0',
      unknown_provenance_requests: '5',
      credits_per_usd: '500000',
      historical_coverage: false,
    },
    inherited: {
      gross_settled_credits: '5',
      refunded_credits: '1',
      net_used_credits: '4',
    },
    combined: {
      gross_settled_credits: '9007199254740998',
      refunded_credits: '2',
      net_used_credits: '9007199254740996',
    },
    historical_coverage: false,
    complete: false,
    used_quota: null,
    credits_per_usd: '500000',
  }
  let payload: unknown = counters
  api.defaults.adapter = async (config) => {
    assert.equal(config.url, '/core/v1/admin/routing/channels/1/counters')
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: true, data: payload },
    }
  }
  const read = await getNativeChannelCounters(scope, 1)
  assert.equal(read.used_quota, null)
  assert.equal(read.balance.recorded_at, null)
  assert.equal(read.native.net_used_credits, '9007199254740992')
  assert.equal(read.combined.net_used_credits, '9007199254740996')
  const lifetime = {
    basis: 'legacy_recorded_plus_native',
    complete: false,
    total_usd: null,
    exact_usd_numerator: null,
    exact_usd_denominator: null,
    legacy_opening: {
      kind: 'imported',
      source_channel_id: '9',
      raw_used_quota: '-9223372036854775808',
      credits_per_usd: '3',
      recorded_usd: '-3074457345618258602.666666666666666667',
      observed_at: null,
      archive_sha256: 'a'.repeat(64),
    },
  }
  payload = { ...counters, lifetime }
  assert.deepEqual(
    (await getNativeChannelCounters(scope, 1)).lifetime,
    lifetime
  )
  for (const invalid of [
    { ...counters, used_quota: '0' },
    { ...counters, complete: true },
    { ...counters, lifetime: { ...lifetime, total_usd: '0' } },
    {
      ...counters,
      lifetime: {
        ...lifetime,
        complete: true,
        total_usd: '0',
        exact_usd_numerator: '0',
        exact_usd_denominator: '1',
      },
    },
    { ...counters, combined: { ...counters.combined, net_used_credits: '0' } },
    {
      ...counters,
      native: { ...counters.native, scope: 'native_channel_window' },
    },
  ]) {
    payload = invalid
    await assert.rejects(getNativeChannelCounters(scope, 1))
  }
})

test('legacy balance configuration reads exact metadata and explicitly replaces or disables probes', async () => {
  const { getNativeBalanceConfiguration, saveNativeLegacyBalance } =
    await import('./native-api')
  const scope = login()
  let version = { routing: 4, pricing: 3 }
  const legacy = { channel_type: 25, cny_per_usd: '7.2500' }
  const manual = {
    path: '/balance',
    json_pointer: '/data/amount',
    unit_label: 'USD',
    require: { json_pointer: '/success', equals: true },
  }
  let requestedLegacy: typeof legacy | null = legacy
  let calls = 0
  api.defaults.adapter = async (config) => {
    calls++
    let data: unknown
    if (config.method === 'get') {
      assert.equal(config.url, '/core/v1/admin/routing/configuration')
      data = {
        version,
        routing: {
          version: 4,
          upstreams: [
            {
              id: 1,
              endpoint: 'https://provider.example',
              protocol: 'openai_chat',
              credential: { id: 1, revision: 1 },
              enabled: true,
            },
          ],
          routes: [],
          groups: [],
          aliases: [],
        },
        prices: { version: 3, rules: [] },
        secret_storage_enabled: true,
        bindings: {
          names: {},
          contexts: [],
          vendors: {},
          models: {},
          discoveries: {},
          price_drafts: {},
          legacy_balance: { '1': legacy },
          balance_probes: { '1': manual },
        },
      }
    } else {
      assert.equal(
        config.url,
        '/core/v1/admin/routing/channels/1/balance-config'
      )
      assert.deepEqual(JSON.parse(String(config.data)), {
        expected_version: version,
        probe: null,
        legacy: requestedLegacy,
      })
      data = {
        version: { routing: version.routing + 1, pricing: version.pricing },
        probe: null,
        legacy: requestedLegacy,
      }
    }
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: true, data },
    }
  }
  assert.deepEqual(await getNativeBalanceConfiguration(scope, 1), {
    version,
    probe: manual,
    legacy,
  })
  const saved = await saveNativeLegacyBalance(scope, 1, version, legacy)
  assert.deepEqual(saved.legacy, legacy)
  version = saved.version
  requestedLegacy = null
  assert.equal(
    (await saveNativeLegacyBalance(scope, 1, version, null)).legacy,
    null
  )
  const before = calls
  for (const rate of ['0', '-1', 'NaN', ' 7', '7 ', '1e999', '0x10']) {
    await assert.rejects(
      saveNativeLegacyBalance(scope, 1, version, {
        channel_type: 25,
        cny_per_usd: rate,
      })
    )
  }
  await assert.rejects(
    saveNativeLegacyBalance(scope, 1, version, {
      channel_type: 20,
      cny_per_usd: '7',
    })
  )
  await assert.rejects(
    saveNativeLegacyBalance(
      { ...scope, sessionId: 'stale' },
      1,
      version,
      legacy
    )
  )
  assert.equal(calls, before)
})

test('legacy balance writes reject incomplete receipts without replaying', async () => {
  const { saveNativeLegacyBalance } = await import('./native-api')
  const scope = login()
  let calls = 0
  api.defaults.adapter = async (config) => {
    calls++
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: true, data: { version: { routing: 2, pricing: 1 } } },
    }
  }
  await assert.rejects(
    saveNativeLegacyBalance(
      scope,
      1,
      { routing: 1, pricing: 1 },
      { channel_type: 43 }
    ),
    /unknown/
  )
  assert.equal(calls, 1)
})

test('channel sampling overrides retain decimal tokens without admitting fractions as routing IDs', () => {
  const raw =
    '{"channel_overrides":{"52":{"parameters":{"temperature":0.15,"top_p":0.95}}}}'
  assert.equal(stringifyNativeDocument(parseNativeDocument(raw)), raw)
  assert.throws(() => parseNativeDocument('{"id":0.1}'))
  assert.throws(() =>
    parseNativeDocument(
      '{"channel_overrides":{"52":{"parameters":{"top_p":1.5}}}}'
    )
  )
})
