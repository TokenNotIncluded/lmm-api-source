/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */

import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  DevRelApiError,
  devRelSearchUrl,
  fetchDevRelDirectory,
  fetchDevRelUser,
  isDevRelSnapshotChanged,
  retryDevRelQuery,
} from './api'
import {
  devRelDraft,
  devRelFilterKey,
  devRelFilters,
  devRelPageCursor,
  formatDevRelMetric,
  nextDevRelPage,
  parseDevRelSearch,
  safeDevRelUrl,
  validateDevRelDraft,
  validateDevRelSearch,
  type DevRelDirectoryResponse,
} from './model'

function page(overrides: Partial<DevRelDirectoryResponse> = {}): DevRelDirectoryResponse {
  return {
    schema: 1,
    generation: 'snapshot-a',
    generated_at: '2026-12-08T00:00:00Z',
    counts: { indexed: 1000, ready: 200, pending: 799, unavailable: 1 },
    sync: {
      discovery_since: 1000,
      refresh_after_id: 200,
      reconcile_since: 500,
      caught_up_at: null,
      last_success_at: '2026-12-08T00:00:00Z',
      retry_after: null,
    },
    users: [],
    has_more: false,
    next_after: null,
    scanned_buckets: 1,
    partial: false,
    ...overrides,
  }
}

test('URL filters and the current batch survive reload; profile selection is not an API filter', () => {
  const input = Object.fromEntries(new URLSearchParams('q=%20Rust%20&company=Acme&min_followers=0&max_repos=42&created_from=2024-02-29&type=User&profile=pending&after=200&generation=snapshot-a&user=9&token=secret'))
  const search = parseDevRelSearch(input)
  assert.deepEqual(search, {
    q: 'Rust', company: 'Acme', type: 'User', min_followers: 0,
    max_repos: 42, created_from: '2024-02-29', profile: 'pending',
    generation: 'snapshot-a', after: 200, user: 9,
  })
  assert.equal(validateDevRelSearch(search), undefined)
  const url = new URL(devRelSearchUrl(search, devRelPageCursor(search)), 'https://example.test')
  assert.equal(url.searchParams.get('after'), '200')
  assert.equal(url.searchParams.get('generation'), 'snapshot-a')
  assert.equal(url.searchParams.get('min_followers'), '0')
  assert.equal(url.searchParams.get('limit'), '20')
  assert.equal(url.searchParams.has('user'), false)
  assert.equal(url.searchParams.has('token'), false)
  assert.equal(devRelFilterKey(search), devRelFilterKey({ ...search, user: 19, after: 900 }))
  assert.deepEqual(devRelFilters(search), {
    q: 'Rust', company: 'Acme', type: 'User', min_followers: 0,
    max_repos: 42, created_from: '2024-02-29', profile: 'pending',
  })
})

test('invalid URL numbers and dates remain visible and block the query', () => {
  for (const value of ['-1', '1.5', 'abc', '1e3', '9007199254740992']) {
    const search = parseDevRelSearch({ min_followers: value })
    assert.equal(search.min_followers, value)
    assert.equal(validateDevRelSearch(search), 'invalidNumber')
  }
  const badDate = parseDevRelSearch({ created_from: '2025-02-29' })
  assert.equal(badDate.created_from, '2025-02-29')
  assert.equal(validateDevRelSearch(badDate), 'invalidDate')
  assert.equal(validateDevRelSearch(parseDevRelSearch({ after: 'bad' })), 'invalidPage')
  assert.equal(validateDevRelSearch(parseDevRelSearch({ after: '10' })), 'invalidPage')
  assert.equal(validateDevRelSearch(parseDevRelSearch({ user: '0' })), 'invalidUser')
  assert.equal(validateDevRelSearch(parseDevRelSearch({ type: 'unexpected' })), 'invalidSelection')
  assert.deepEqual(parseDevRelSearch({ min_followers: '  ', after: '', user: null }), {})
})

test('filter ranges are checked without swapping or silently removing user input', () => {
  const numeric = devRelDraft({ min_followers: 20, max_followers: 5 })
  assert.equal(validateDevRelDraft(numeric), 'invalidNumberRange')
  assert.equal(numeric.min_followers, '20')
  assert.equal(numeric.max_followers, '5')
  assert.equal(validateDevRelDraft(devRelDraft({ created_from: '2026-01-01', created_to: '2025-12-31' })), 'invalidDateRange')
  assert.equal(validateDevRelDraft(devRelDraft({ min_repos: 0, max_repos: 0 })), undefined)
})

test('unknown GitHub metrics never become zero, while observed zero remains zero', () => {
  assert.equal(formatDevRelMetric(null), '—')
  assert.equal(formatDevRelMetric(undefined), '—')
  assert.equal(formatDevRelMetric(Number.NaN), '—')
  assert.equal(formatDevRelMetric(0), '0')
  assert.equal(formatDevRelMetric(1234, 'en'), '1,234')
})

test('an empty partial batch still supplies the next snapshot cursor', () => {
  const partial = page({ users: [], partial: true, has_more: true, next_after: 300 })
  assert.deepEqual(nextDevRelPage(partial), { after: 300, generation: 'snapshot-a' })
  assert.equal(nextDevRelPage(page()), undefined)
})

test('profile links permit only absolute HTTP(S) URLs without embedded credentials', () => {
  assert.equal(safeDevRelUrl('https://github.com/octocat'), 'https://github.com/octocat')
  assert.equal(safeDevRelUrl('http://example.com'), 'http://example.com/')
  for (const value of ['javascript:alert(1)', 'data:text/html,test', 'file:///etc/passwd', '//example.com', 'https://user:password@example.com', 'example.com']) {
    assert.equal(safeDevRelUrl(value), undefined)
  }
})

test('API requests pass cancellation through and preserve empty partial pages', async () => {
  const controller = new AbortController()
  let requestSignal: AbortSignal | null | undefined
  const partial = page({ partial: true, has_more: true, next_after: 300 })
  const fetcher = (async (_url: unknown, init?: RequestInit) => {
    requestSignal = init?.signal
    return new Response(JSON.stringify(partial), { status: 200 })
  }) as typeof fetch
  const response = await fetchDevRelDirectory({ company: 'Acme' }, {}, controller.signal, fetcher)
  assert.equal(requestSignal, controller.signal)
  assert.equal(response.users.length, 0)
  assert.equal(response.has_more, true)
  assert.deepEqual(nextDevRelPage(response), { after: 300, generation: 'snapshot-a' })
})

test('snapshot conflicts are distinct from other failures and are not blindly retried', async () => {
  const fetcher = (async () => new Response(JSON.stringify({ error: { code: 'devrel_snapshot_changed', message: 'Index updated' } }), { status: 409 })) as typeof fetch
  await assert.rejects(fetchDevRelDirectory({}, { after: 100, generation: 'old' }, undefined, fetcher), (error: unknown) => {
    assert.equal(isDevRelSnapshotChanged(error), true)
    assert.equal(retryDevRelQuery(0, error), false)
    return true
  })
  assert.equal(isDevRelSnapshotChanged(new DevRelApiError('Conflict', 409, 'another_conflict')), false)
  assert.equal(retryDevRelQuery(0, new DevRelApiError('Unavailable', 503, 'unavailable')), true)
  assert.equal(retryDevRelQuery(1, new DevRelApiError('Unavailable', 503, 'unavailable')), false)
  assert.equal(retryDevRelQuery(0, new DevRelApiError('Limited', 429, 'limited')), false)
})

test('a malformed pagination response and a mismatched profile ID are visible errors', async () => {
  const badCursor = (async () => new Response(JSON.stringify(page({ has_more: true, next_after: null })), { status: 200 })) as typeof fetch
  await assert.rejects(fetchDevRelDirectory({}, {}, undefined, badCursor), (error: unknown) => error instanceof DevRelApiError && error.code === 'devrel_invalid_response')
  const wrongProfile = (async () => new Response(JSON.stringify({ schema: 1, generation: 'a', user: { github: { id: 2, login: 'someone-else' }, meta: { status: 'ready' } } }), { status: 200 })) as typeof fetch
  await assert.rejects(fetchDevRelUser(1, undefined, wrongProfile), (error: unknown) => error instanceof DevRelApiError && error.code === 'devrel_invalid_response')
})

