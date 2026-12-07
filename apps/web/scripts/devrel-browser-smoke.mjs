/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */

import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdir, writeFile } from 'node:fs/promises'
import path from 'node:path'

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright')
const origin = process.env.WEB_ORIGIN ?? 'http://127.0.0.1:4174'
const artifactDir = process.env.ARTIFACT_DIR ?? '/tmp/devrel-browser-smoke'
await mkdir(artifactDir, { recursive: true })

const now = Math.floor(Date.now() / 1000)
const bundle = {
  access_token: 'synthetic-devrel-browser-access',
  token_type: 'Bearer',
  access_expires_at: now + 3600,
  user: { id: 17, username: 'devrel-user', role: 1 },
  session: {
    sid: 'devrel-browser',
    current: true,
    login_method: 'test',
    ip: '127.0.0.1',
    user_agent: 'chromium',
    created_at: now,
    last_active_at: now,
    expires_at: now + 3600,
  },
}

function profile(id, login, overrides = {}, status = 'ready') {
  return {
    github: {
      id,
      login,
      type: 'User',
      avatar_url: null,
      html_url: `https://github.com/${login}`,
      name: login,
      bio: 'Public profile metadata for the DevRel browser test.',
      company: 'Example Labs',
      location: 'Taipei',
      blog: 'https://example.com',
      public_repos: 0,
      public_gists: 0,
      followers: 0,
      following: 0,
      created_at: '2020-01-01T00:00:00Z',
      updated_at: '2026-12-08T00:00:00Z',
      ...overrides,
    },
    meta: {
      status,
      source_url: `https://api.github.com/users/${login}`,
      checked_at: status === 'pending' ? null : '2026-12-08T00:00:00Z',
      fetched_at: status === 'pending' ? null : '2026-12-08T00:00:00Z',
      etag: status === 'pending' ? null : '"fixture-etag"',
    },
  }
}

const zeroProfile = profile(1, 'ada-zero', { name: 'Ada Zero', bio: 'Rust systems developer.' })
const pendingProfile = profile(2, 'queued-developer', {
  name: null, bio: null, company: null, location: null, blog: null,
  public_repos: null, public_gists: null, followers: null, following: null,
  created_at: null, updated_at: null,
}, 'pending')
const filteredProfile = profile(10, 'filtered-organization', {
  name: 'Advanced Filter Result', type: 'Organization', company: 'Acme Dev', location: 'Tokyo',
  bio: 'Rust tools and public developer resources.', followers: 0, public_repos: 3,
})
const secondProfile = profile(25, 'second-batch', {
  name: 'Second Batch Result', type: 'Organization', company: 'Acme Dev', location: 'Tokyo',
  bio: 'Rust libraries.', followers: 17, public_repos: 4,
})
const oldSnapshotProfile = profile(11, 'original-snapshot', { name: 'Original Snapshot' })
const newSnapshotProfile = profile(30, 'fresh-snapshot', { name: 'Fresh Snapshot' })
const partialProfile = profile(51, 'after-scan', { name: 'Found After Scan', followers: 12, public_repos: 2 })
const profilesById = new Map([
  zeroProfile, pendingProfile, filteredProfile, secondProfile,
  oldSnapshotProfile, newSnapshotProfile, partialProfile,
].map((user) => [user.github.id, user]))

function directory(users, overrides = {}) {
  return {
    schema: 1,
    generation: 'snapshot-a',
    generated_at: '2026-12-08T00:00:00Z',
    counts: { indexed: 2345, ready: 345, pending: 1999, unavailable: 1 },
    sync: {
      discovery_since: 4000,
      refresh_after_id: 500,
      reconcile_since: 800,
      caught_up_at: null,
      last_success_at: '2026-12-08T00:00:00Z',
      retry_after: null,
    },
    users,
    has_more: false,
    next_after: null,
    scanned_buckets: 1,
    partial: false,
    ...overrides,
  }
}

const state = {
  conflictOnNext: false,
  refreshGeneration: 'snapshot-a',
  conflicts: 0,
  searchRequests: [],
  requests: [],
  pageErrors: [],
}
const browser = await chromium.launch({ headless: true })
const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, colorScheme: 'light', reducedMotion: 'reduce' })
await context.addInitScript(() => {
  localStorage.setItem('i18nextLng', 'en')
  localStorage.setItem('lmm:source-consent:v2', 'no')
})

await context.route('**/*', async (route) => {
  const request = route.request()
  const url = new URL(request.url())
  if (url.origin !== new URL(origin).origin) {
    await route.abort('blockedbyclient')
    return
  }
  if (!url.pathname.startsWith('/api/')) {
    await route.continue()
    return
  }
  state.requests.push(`${request.method()} ${url.pathname}${url.search}`)
  const send = (data) => route.fulfill({ json: { success: true, data } })
  if (url.pathname === '/api/setup') return send({ status: true })
  if (url.pathname === '/api/status') return send({ system_name: 'LMM API' })
  if (url.pathname === '/api/user/auth/refresh') return send(bundle)
  if (url.pathname === '/api/user/self') return send(bundle.user)
  if (url.pathname === '/api/user/self/announcements') return send([])
  if (url.pathname === '/api/user/self/handle') return send({ handle: 'devrel-user', needs_setup: false, next_change_at: null })
  if (url.pathname === '/api/notice') return send('')
  if (url.pathname === '/api/devrel/search') {
    state.searchRequests.push(new URL(url))
    const q = url.searchParams.get('q')
    const after = url.searchParams.get('after')
    if (q === 'refresh') {
      if (after && state.conflictOnNext) {
        state.conflictOnNext = false
        state.refreshGeneration = 'snapshot-b'
        state.conflicts += 1
        return route.fulfill({ status: 409, json: { error: { code: 'devrel_snapshot_changed', message: 'The directory index was updated.' } } })
      }
      return route.fulfill({ json: state.refreshGeneration === 'snapshot-b'
        ? directory([newSnapshotProfile], { generation: 'snapshot-b' })
        : directory([oldSnapshotProfile], { has_more: true, next_after: 20 }) })
    }
    if (q === 'partial') {
      return route.fulfill({ json: after
        ? directory([partialProfile])
        : directory([], { has_more: true, next_after: 50, partial: true, scanned_buckets: 64 }) })
    }
    if (q === 'Rust') {
      return route.fulfill({ json: after
        ? directory([secondProfile])
        : directory([filteredProfile], { has_more: true, next_after: 20 }) })
    }
    return route.fulfill({ json: directory([zeroProfile, pendingProfile]) })
  }
  const detailMatch = url.pathname.match(/^\/api\/devrel\/users\/(\d+)$/)
  if (detailMatch) {
    const user = profilesById.get(Number(detailMatch[1]))
    return user
      ? route.fulfill({ json: { schema: 1, generation: 'snapshot-a', user } })
      : route.fulfill({ status: 404, json: { error: { code: 'devrel_user_not_found', message: 'Profile not found.' } } })
  }
  return send({})
})

const page = await context.newPage()
page.setDefaultTimeout(15_000)
page.on('pageerror', (error) => state.pageErrors.push(error.stack ?? error.message))

async function step(name, action) {
  await action()
  console.log(`PASS ${name}`)
}

async function visit(search = '') {
  await page.goto(`${origin}/devrel${search}`, { waitUntil: 'domcontentloaded' })
  await page.getByRole('heading', { name: 'DevRel', exact: true }).waitFor()
}

async function waitForProfile(name) {
  await page.getByRole('article').filter({ hasText: name }).waitFor()
}

function canonicalSearch(url) {
  return [...new URL(url).searchParams.entries()].sort(([a], [b]) => a.localeCompare(b))
}

async function metric(name, label) {
  const row = page.getByRole('article').filter({ hasText: name })
  return row.getByText(label, { exact: true }).evaluate((element) => element.nextElementSibling?.textContent?.trim())
}

async function settleInvalidSearch() {
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))))
  await page.waitForTimeout(150)
}

try {
  await step('observed zero and unknown metadata remain distinct', async () => {
    await visit()
    await waitForProfile('Ada Zero')
    await waitForProfile('@queued-developer')
    assert.equal(await metric('Ada Zero', 'Followers'), '0')
    assert.equal(await metric('Ada Zero', 'Public repositories'), '0')
    assert.equal(await metric('@queued-developer', 'Followers'), '—')
    assert.equal(await metric('@queued-developer', 'Public repositories'), '—')
  })

  await step('advanced filters are sent to the API and survive reload', async () => {
    await page.getByText('Advanced filters', { exact: true }).click()
    await page.getByRole('searchbox', { name: 'Search profiles' }).fill('Rust')
    await page.getByLabel('Username', { exact: true }).fill('filtered')
    await page.getByLabel('Company', { exact: true }).fill('Acme Dev')
    await page.getByLabel('Location', { exact: true }).fill('Tokyo')
    await page.getByLabel('Account type', { exact: true }).selectOption('Organization')
    await page.getByLabel('Minimum followers', { exact: true }).fill('0')
    await page.getByLabel('Maximum followers', { exact: true }).fill('100')
    await page.getByLabel('Minimum public repositories', { exact: true }).fill('0')
    await page.getByLabel('Maximum public repositories', { exact: true }).fill('5')
    await page.getByLabel('Created on or after', { exact: true }).fill('2020-01-01')
    await page.getByLabel('Created on or before', { exact: true }).fill('2026-12-08')
    await page.getByLabel('Profile metadata', { exact: true }).selectOption('ready')
    await page.locator('form').getByRole('button', { name: 'Search', exact: true }).click()
    await waitForProfile('Advanced Filter Result')
    const expected = {
      q: 'Rust', login: 'filtered', company: 'Acme Dev', location: 'Tokyo', type: 'Organization',
      min_followers: '0', max_followers: '100', min_repos: '0', max_repos: '5',
      created_from: '2020-01-01', created_to: '2026-12-08', profile: 'ready',
    }
    const routeUrl = new URL(page.url())
    const apiUrl = state.searchRequests.at(-1)
    for (const [key, value] of Object.entries(expected)) {
      assert.equal(routeUrl.searchParams.get(key), value, `URL filter ${key}`)
      assert.equal(apiUrl.searchParams.get(key), value, `API filter ${key}`)
    }
    assert.equal(apiUrl.searchParams.get('limit'), '20')
    assert.equal(routeUrl.searchParams.has('after'), false)
    await page.reload({ waitUntil: 'domcontentloaded' })
    await waitForProfile('Advanced Filter Result')
    assert.equal(await page.getByRole('searchbox', { name: 'Search profiles' }).inputValue(), 'Rust')
    assert.equal(await page.getByLabel('Minimum followers', { exact: true }).inputValue(), '0')
    assert.equal(await page.getByLabel('Company', { exact: true }).inputValue(), 'Acme Dev')
  })

  await step('batch cursors survive reload and browser back/forward', async () => {
    await page.getByRole('button', { name: 'Next batch', exact: true }).click()
    await waitForProfile('Second Batch Result')
    const secondUrl = page.url()
    assert.equal(new URL(secondUrl).searchParams.get('after'), '20')
    assert.equal(new URL(secondUrl).searchParams.get('generation'), 'snapshot-a')
    assert.equal(new URL(secondUrl).searchParams.get('company'), 'Acme Dev')
    await page.reload({ waitUntil: 'domcontentloaded' })
    await waitForProfile('Second Batch Result')
    await page.goBack({ waitUntil: 'domcontentloaded' })
    await waitForProfile('Advanced Filter Result')
    assert.equal(new URL(page.url()).searchParams.has('after'), false)
    await page.goForward({ waitUntil: 'domcontentloaded' })
    await waitForProfile('Second Batch Result')
    assert.deepEqual(canonicalSearch(page.url()), canonicalSearch(secondUrl))
  })

  await step('profile dialog preserves submitted filters, batch, and an unsubmitted company draft', async () => {
    const directoryUrl = page.url()
    const companyInput = page.getByLabel('Company', { exact: true })
    if (!(await companyInput.isVisible())) {
      await page.locator('summary').filter({ hasText: 'Advanced filters' }).click()
    }
    await companyInput.fill('Unsubmitted Company Draft')
    await page.getByRole('button', { name: /Second Batch Result/ }).click()
    const dialog = page.getByRole('dialog')
    await dialog.waitFor()
    await dialog.getByRole('heading', { name: 'Second Batch Result', exact: true }).waitFor()
    assert.equal(new URL(page.url()).searchParams.get('user'), '25')
    assert.equal(new URL(page.url()).searchParams.get('after'), '20')
    assert.equal(new URL(page.url()).searchParams.get('company'), 'Acme Dev')
    assert.equal(await companyInput.inputValue(), 'Unsubmitted Company Draft')
    await dialog.getByText('Original JSON', { exact: true }).click()
    const raw = JSON.parse(await dialog.locator('pre').innerText())
    assert.equal(raw.github.id, 25)
    assert.equal(raw.github.followers, 17)
    assert.equal(raw.meta.status, 'ready')
    await dialog.getByRole('button', { name: 'Close profile', exact: true }).click()
    await dialog.waitFor({ state: 'hidden' })
    assert.deepEqual(canonicalSearch(page.url()), canonicalSearch(directoryUrl))
    assert.equal(await companyInput.inputValue(), 'Unsubmitted Company Draft')
    await waitForProfile('Second Batch Result')
  })

  await step('generation conflict refreshes the first batch and retains filters', async () => {
    await visit('?q=refresh&company=Acme')
    await waitForProfile('Original Snapshot')
    const firstRequestsBefore = state.searchRequests.filter((url) => url.searchParams.get('q') === 'refresh' && !url.searchParams.has('after')).length
    state.conflictOnNext = true
    await page.getByRole('button', { name: 'Next batch', exact: true }).click()
    await page.getByText('The index was updated. Your filters are preserved; showing the first batch.', { exact: true }).waitFor()
    await waitForProfile('Fresh Snapshot')
    const current = new URL(page.url())
    assert.equal(current.searchParams.get('q'), 'refresh')
    assert.equal(current.searchParams.get('company'), 'Acme')
    assert.equal(current.searchParams.has('after'), false)
    assert.equal(current.searchParams.has('generation'), false)
    assert.equal(state.conflicts, 1)
    assert.ok(state.searchRequests.filter((url) => url.searchParams.get('q') === 'refresh' && !url.searchParams.has('after')).length > firstRequestsBefore, 'the first batch must be fetched again after a snapshot conflict')
    assert.equal(await page.getByRole('article').filter({ hasText: 'Original Snapshot' }).count(), 0)
  })

  await step('an empty partial batch keeps its continuation available', async () => {
    await visit('?q=partial')
    await page.getByText('No matches in this batch. Continue searching the remaining index.', { exact: true }).waitFor()
    assert.equal(await page.getByText('No matching profiles', { exact: true }).count(), 0)
    await page.getByRole('button', { name: 'Continue searching', exact: true }).click()
    await waitForProfile('Found After Scan')
    const current = new URL(page.url())
    assert.equal(current.searchParams.get('q'), 'partial')
    assert.equal(current.searchParams.get('after'), '50')
    assert.equal(current.searchParams.get('generation'), 'snapshot-a')
  })

  await step('invalid URL filters are visible and do not start a directory request', async () => {
    const cases = [
      ['?min_followers=oops', 'Enter a whole number of zero or greater.'],
      ['?min_followers=5&max_followers=1', 'A minimum cannot be greater than its maximum.'],
      ['?created_from=2025-02-29', 'Enter a valid date in YYYY-MM-DD format.'],
    ]
    for (const [search, message] of cases) {
      const before = state.searchRequests.length
      await visit(search)
      await page.getByText(message, { exact: true }).waitFor()
      await settleInvalidSearch()
      assert.equal(state.searchRequests.length, before, `invalid filter triggered a request: ${search}`)
    }
    await page.getByRole('button', { name: 'Clear filters', exact: true }).click()
    await waitForProfile('Ada Zero')
    assert.deepEqual(canonicalSearch(page.url()), [])
  })

  await step('desktop and mobile render in light and dark themes', async () => {
    await visit()
    await waitForProfile('Ada Zero')
    for (const [size, viewport] of [
      ['desktop', { width: 1440, height: 1000 }],
      ['mobile', { width: 390, height: 844 }],
    ]) {
      await page.setViewportSize(viewport)
      let lightScreenshotHash
      for (const theme of ['light', 'dark']) {
        await context.addCookies([{ name: 'vite-ui-theme', value: theme, url: origin }])
        await page.emulateMedia({ colorScheme: theme, reducedMotion: 'reduce' })
        await page.reload({ waitUntil: 'domcontentloaded' })
        await waitForProfile('Ada Zero')
        await page.waitForFunction((value) =>
          document.documentElement.classList.contains(value) &&
          !document.documentElement.classList.contains(value === 'light' ? 'dark' : 'light'), theme)
        assert.ok(await page.locator('form').getByRole('button', { name: 'Search', exact: true }).isVisible())
        const hasHorizontalOverflow = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth + 1)
        assert.equal(hasHorizontalOverflow, false, `${size}/${theme}: horizontal page overflow`)
        const screenshot = await page.screenshot({ path: path.join(artifactDir, `devrel-${size}-${theme}.png`), fullPage: true, animations: 'disabled' })
        const screenshotHash = createHash('sha256').update(screenshot).digest('hex')
        if (theme === 'light') lightScreenshotHash = screenshotHash
        else assert.notEqual(screenshotHash, lightScreenshotHash, `${size}: light and dark screenshots must differ`)
      }
    }
  })

  assert.deepEqual(state.pageErrors, [], 'unexpected browser page errors')
  console.log(`DevRel browser smoke passed. Screenshots: ${artifactDir}`)
} catch (error) {
  const diagnostics = {
    url: page.url(),
    body: (await page.locator('body').innerText().catch(() => '')).slice(0, 1400),
    requests: state.requests.slice(-40),
    pageErrors: state.pageErrors,
  }
  console.error('DevRel browser smoke failed:', error)
  console.error(JSON.stringify(diagnostics, null, 2))
  await writeFile(path.join(artifactDir, 'devrel-browser-diagnostics.json'), JSON.stringify(diagnostics, null, 2)).catch(() => {})
  await page.screenshot({ path: path.join(artifactDir, 'devrel-failure.png'), fullPage: true, animations: 'disabled' }).catch(() => {})
  throw error
} finally {
  await context.close()
  await browser.close()
}
