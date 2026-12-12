/*
Copyright (C) 2023-2026 QuantumNous
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.
*/
import assert from 'node:assert/strict'
import { after, test } from 'node:test'

import { Window } from 'happy-dom'

const dom = new Window({ url: 'http://localhost' })
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'customElements',
  'CSSStyleSheet',
  'HTMLInputElement',
  'HTMLButtonElement',
  'SVGElement',
  'Node',
  'Element',
  'Event',
  'KeyboardEvent',
  'PointerEvent',
  'MouseEvent',
  'CustomEvent',
  'MutationObserver',
  'ResizeObserver',
  'requestAnimationFrame',
  'cancelAnimationFrame',
  'getComputedStyle',
  'localStorage',
  'scrollTo',
] as const) {
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: dom[key],
  })
}
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })
after(() => dom.close())

const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { QueryClient, QueryClientProvider } =
  await import('@tanstack/react-query')
const {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  isRedirect,
  RouterProvider,
} = await import('@tanstack/react-router')
const { dataTableFeatures, useTable } = await import('@/lib/table')
const { createInstance } = await import('i18next')
const { initReactI18next, I18nextProvider } = await import('react-i18next')
const { CommonLogsFilterBar } = await import('../common-logs-filter-bar')
const { UsageLogsProvider, useUsageLogsContext } =
  await import('../usage-logs-provider')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const { AxiosError } = await import('axios')
const { Route: UsageLogsRoute } =
  await import('@/routes/_authenticated/usage-logs/$section')
const { readLogsPage } = await import('../../api')
const { buildApiParams } = await import('../../lib/utils')
const i18n = createInstance()
await i18n
  .use(initReactI18next)
  .init({ lng: 'en', resources: {}, fallbackLng: 'en' })

function Controls() {
  const { setSensitiveVisible, setViewScope, setUsageSource } =
    useUsageLogsContext()
  return (
    <>
      <button type='button' onClick={() => setSensitiveVisible(false)}>
        Mask test
      </button>
      <button type='button' onClick={() => setSensitiveVisible(true)}>
        Reveal test
      </button>
      <button type='button' onClick={() => setUsageSource('historical')}>
        History test
      </button>
      <button type='button' onClick={() => setUsageSource('native')}>
        Current test
      </button>
      <button type='button' onClick={() => setViewScope('self')}>
        Personal test
      </button>
    </>
  )
}

function Fixture({ resultCount }: { resultCount?: number }) {
  const table = useTable({
    data: [],
    columns: [],
    features: dataTableFeatures,
  })
  return (
    <UsageLogsProvider>
      <Controls />
      <CommonLogsFilterBar table={table} resultCount={resultCount} />
    </UsageLogsProvider>
  )
}

async function renderFilter(
  admin = false,
  failGroups = false,
  paginated = false,
  resultCount?: number
) {
  const originalAdapter = api.defaults.adapter
  const requests: string[] = []
  const nativePages: number[] = []
  useAuthStore.getState().auth.setBundle({
    access_token: 'synthetic-history-filter-session',
    token_type: 'Bearer',
    access_expires_at: 4_000_000_000,
    user: { id: 7, username: 'tester', role: admin ? 100 : 1 },
    session: {
      sid: 'history-filter-session',
      current: true,
      login_method: 'password',
      ip: null,
      user_agent: null,
      created_at: 1,
      last_active_at: 1,
      expires_at: 4_000_000_000,
    },
  })
  api.defaults.adapter = async (config) => {
    requests.push(config.url ?? '')
    const groups =
      config.url === '/core/v1/admin/users/groups' ||
      config.url === '/api/user/self/groups'
    if (groups && failGroups) {
      throw new AxiosError(
        'groups unavailable',
        'ERR_BAD_RESPONSE',
        config,
        undefined,
        {
          config,
          headers: {},
          status: 503,
          statusText: 'Service Unavailable',
          data: { error: { code: 'unavailable' } },
        }
      )
    }
    if (config.url === '/core/v1/admin/users/groups') {
      const page = Number(config.params?.page)
      nativePages.push(page)
      assert.equal(config.params?.page_size, 20)
      assert.equal(config.skipErrorHandler, true)
      assert.equal(config.authScope?.userId, 7)
      assert.equal(config.authScope?.sessionId, 'history-filter-session')
      return {
        config,
        headers: {},
        status: 200,
        statusText: 'OK',
        data: {
          version: 1,
          items: paginated
            ? Array.from(
                { length: page === 1 ? 20 : 1 },
                (_, index) =>
                  `grant-${String((page - 1) * 20 + index).padStart(2, '0')}`
              )
            : ['admin-only', 'auto', 'default'],
          total: paginated ? 21 : 3,
          page,
          page_size: 20,
          source: 'enabled_explicit_user_routing_grants',
        },
      }
    }
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: {
        success: true,
        data:
          config.url === '/api/user/self/groups'
            ? {
                default: { ratio: 1 },
                premium: { ratio: 2 },
                auto: { ratio: 1 },
              }
            : { quota: 0, rpm: 0, tpm: 0 },
      },
    }
  }
  const rootRoute = createRootRoute()
  const authRoute = createRoute({
    getParentRoute: () => rootRoute,
    id: '_authenticated',
  })
  const logsRoute = createRoute({
    getParentRoute: () => authRoute,
    path: '/usage-logs/$section',
    component: () => <Fixture resultCount={resultCount} />,
    beforeLoad: ({ params, search }) =>
      UsageLogsRoute.options.beforeLoad?.({ params, search } as never),
    validateSearch: (search: Record<string, unknown>) => search,
  })
  const router = createRouter({
    routeTree: rootRoute.addChildren([authRoute.addChildren([logsRoute])]),
    history: createMemoryHistory({
      initialEntries: ['/usage-logs/common?group=historical'],
    }),
  })
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  const container = document.createElement('div')
  document.body.append(container)
  const root = createRoot(container)
  await act(async () => {
    await router.load()
    root.render(
      <I18nextProvider i18n={i18n}>
        <QueryClientProvider client={client}>
          <RouterProvider router={router} />
        </QueryClientProvider>
      </I18nextProvider>
    )
  })
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 30))
  })
  return {
    container,
    router,
    requests,
    nativePages,
    async cleanup() {
      await act(async () => root.unmount())
      client.clear()
      container.remove()
      api.defaults.adapter = originalAdapter
      useAuthStore.getState().auth.reset('idle')
    },
  }
}

function groupInput(): HTMLInputElement {
  const input = document.querySelector<HTMLInputElement>(
    'input[aria-label="Group"]'
  )
  assert.ok(input)
  return input
}
async function press(input: HTMLInputElement, key: string) {
  await act(async () => {
    input.dispatchEvent(
      new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })
    )
  })
}
async function clickButton(label: string) {
  const button = [...document.querySelectorAll('button')].find(
    (item) => item.textContent === label
  )
  assert.ok(button, `button ${label}`)
  await act(async () => button.click())
}
function options() {
  return [...document.querySelectorAll('[role="option"]')].map((item) =>
    item.textContent?.trim()
  )
}

test('personal group choices retain history, select before Enter submits, and respect masking', async () => {
  const fixture = await renderFilter()
  try {
    const input = groupInput()
    await act(async () => input.focus())
    assert.equal(input.value, 'historical')
    assert.deepEqual(options(), ['default', 'premium'])
    assert.equal(fixture.requests.includes('/api/group/'), false)
    await act(async () => {
      const setValue = Object.getOwnPropertyDescriptor(
        HTMLInputElement.prototype,
        'value'
      )?.set
      assert.ok(setValue)
      setValue.call(input, 'def')
      input.dispatchEvent(new Event('input', { bubbles: true }))
    })
    assert.deepEqual(options(), ['default'])
    await press(input, 'ArrowDown')
    await press(input, 'Enter')
    assert.equal(input.value, 'default')
    assert.equal(fixture.router.state.location.search.group, 'historical')
    await press(input, 'Enter')
    assert.equal(fixture.router.state.location.search.group, 'default')
    await act(async () => {
      input.blur()
      input.focus()
    })
    await clickButton('Mask test')
    assert.equal(groupInput().type, 'password')
    assert.equal(document.querySelector('[role="listbox"]'), null)
    await clickButton('Reveal test')
    assert.equal(groupInput().value, 'default')
    await act(async () => groupInput().focus())
    await act(async () => groupInput().blur())
    assert.equal(document.querySelector('[role="listbox"]'), null)
  } finally {
    await fixture.cleanup()
  }
})

test('admin switching to personal scope loads only personal choices', async () => {
  const fixture = await renderFilter(true)
  try {
    await act(async () => groupInput().focus())
    assert.deepEqual(options(), ['admin-only', 'default'])
    assert.ok(fixture.requests.includes('/core/v1/admin/users/groups'))
    assert.equal(fixture.requests.includes('/api/group/'), false)
    assert.equal(
      fixture.container
        .querySelector('[data-group-source]')
        ?.getAttribute('data-group-source'),
      'enabled_explicit_user_routing_grants'
    )
    await clickButton('Personal test')
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 30))
      groupInput().focus()
    })
    assert.ok(fixture.requests.includes('/api/user/self/groups'))
    assert.deepEqual(options(), ['default', 'premium'])
  } finally {
    await fixture.cleanup()
  }
})

test('admin suggestions never prevent an ungranted historical group filter', async () => {
  const fixture = await renderFilter(true)
  try {
    const input = groupInput()
    await act(async () => input.focus())
    assert.deepEqual(options(), ['admin-only', 'default'])
    const historical = '历史[disabled/old]'
    await act(async () => {
      const setValue = Object.getOwnPropertyDescriptor(
        HTMLInputElement.prototype,
        'value'
      )?.set
      assert.ok(setValue)
      setValue.call(input, historical)
      input.dispatchEvent(new Event('input', { bubbles: true }))
    })
    assert.equal(options().includes(historical), false)
    await press(input, 'Enter')
    await press(input, 'Enter')
    assert.equal(fixture.router.state.location.search.group, historical)
  } finally {
    await fixture.cleanup()
  }
})

test('admin grant suggestions load later native pages only on request', async () => {
  const fixture = await renderFilter(true, false, true)
  try {
    await act(async () => groupInput().focus())
    assert.equal(options().length, 20)
    assert.deepEqual(fixture.nativePages, [1])
    await clickButton('Load more')
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 30))
      groupInput().focus()
    })
    assert.equal(options().length, 21)
    assert.deepEqual(fixture.nativePages, [1, 2])
    assert.ok(options().includes('grant-20'))
  } finally {
    await fixture.cleanup()
  }
})

test('unavailable native admin suggestions stay visibly unavailable and preserve free text', async () => {
  const fixture = await renderFilter(true, true)
  try {
    assert.match(
      fixture.container.textContent ?? '',
      /Group directory is unavailable\./
    )
    const input = groupInput()
    await act(async () => input.focus())
    assert.equal(input.value, 'historical')
    await press(input, 'Enter')
    await press(input, 'Enter')
    assert.equal(fixture.router.state.location.search.group, 'historical')
    assert.equal(
      fixture.requests.filter((url) => url === '/core/v1/admin/users/groups')
        .length,
      1
    )
  } finally {
    await fixture.cleanup()
  }
})

test('failed suggestions still allow a historical custom group to be submitted', async () => {
  const fixture = await renderFilter(false, true)
  try {
    const input = groupInput()
    await act(async () => input.focus())
    assert.equal(input.value, 'historical')
    await press(input, 'Enter')
    await press(input, 'Enter')
    assert.equal(fixture.router.state.location.search.group, 'historical')
  } finally {
    await fixture.cleanup()
  }
})

function captureDownloads() {
  const originalCreate = URL.createObjectURL
  const originalRevoke = URL.revokeObjectURL
  const originalClick = dom.HTMLAnchorElement.prototype.click
  const blobs: Blob[] = []
  const files: string[] = []
  const revoked: string[] = []
  URL.createObjectURL = (blob) => {
    assert.ok(blob instanceof Blob)
    blobs.push(blob)
    return 'blob:synthetic-usage-export'
  }
  URL.revokeObjectURL = (url) => {
    revoked.push(url)
  }
  dom.HTMLAnchorElement.prototype.click = function () {
    files.push(this.download)
  }
  return {
    blobs,
    files,
    revoked,
    restore() {
      URL.createObjectURL = originalCreate
      URL.revokeObjectURL = originalRevoke
      dom.HTMLAnchorElement.prototype.click = originalClick
    },
  }
}

for (const mode of [
  { name: 'personal', admin: false, historical: false, self: false },
  { name: 'admin', admin: true, historical: false, self: false },
  { name: 'historical admin', admin: true, historical: true, self: false },
]) {
  test(`${mode.name} export downloads the applied filters across pages`, async () => {
    const fixture = await renderFilter(mode.admin)
    const download = captureDownloads()
    const historical = mode.historical && !mode.self
    const isAdmin = mode.admin && !mode.self
    const csv =
      '"raw_quota","quota_usd","quota_money_available"\r\n"9007199254740993","","false"\r\n'
    try {
      if (mode.historical) {
        await clickButton('History test')
        assert.ok(
          fixture.requests.some((url) => url.startsWith('/api/log/stat?'))
        )
      }
      if (mode.self) await clickButton('Personal test')
      let reads = 0
      api.defaults.adapter = async (config) => {
        reads += 1
        const url = new URL(config.url ?? '', 'https://example.invalid')
        assert.equal(
          url.pathname,
          historical
            ? '/api/finance/export'
            : `/core/v1/usage/${isAdmin ? 'admin' : 'self'}/export.csv`
        )
        assert.equal(config.headers.get('Accept'), 'text/csv')
        assert.equal(url.searchParams.get('group'), 'historical')
        assert.equal(url.searchParams.has('p'), false)
        assert.equal(url.searchParams.has('page_size'), false)
        return {
          config,
          headers: { 'content-type': 'text/csv' },
          status: 200,
          statusText: 'OK',
          data: new Blob([csv]),
        }
      }
      await clickButton('Export CSV')
      assert.equal(reads, 1)
      assert.deepEqual(download.files, [
        historical ? 'lmm-historical-usage.csv' : 'lmm-native-usage.csv',
      ])
      assert.deepEqual(download.revoked, ['blob:synthetic-usage-export'])
      assert.equal(await download.blobs[0]?.text(), csv)
      assert.equal(fixture.container.querySelector('[role="alert"]'), null)
    } finally {
      download.restore()
      await fixture.cleanup()
    }
  })
}

test('switching historical usage to self preserves the source and never exposes admin export', async () => {
  const fixture = await renderFilter(true)
  try {
    await clickButton('History test')
    fixture.requests.length = 0
    await clickButton('Personal test')
    assert.ok(
      fixture.requests.some((url) =>
        url.startsWith('/api/log/self/history/stat?')
      )
    )
    assert.equal(
      fixture.requests.some((url) => url.startsWith('/api/log/self/stat?')),
      false
    )
    assert.equal(
      Array.from(fixture.container.querySelectorAll('button')).some((button) =>
        button.textContent?.includes('Export CSV')
      ),
      false
    )
    await clickButton('Current test')
    assert.ok(
      fixture.requests.some((url) => url.startsWith('/api/log/self/stat?'))
    )
    assert.ok(
      Array.from(fixture.container.querySelectorAll('button')).some((button) =>
        button.textContent?.includes('Export CSV')
      )
    )
  } finally {
    await fixture.cleanup()
  }
})

test('historical export failures stay visible, create no download and permit retry', async () => {
  const fixture = await renderFilter(true)
  const download = captureDownloads()
  try {
    await clickButton('History test')
    let reads = 0
    api.defaults.adapter = async (config) => {
      reads += 1
      if (reads === 1) {
        throw new AxiosError(
          'History unavailable',
          'ERR_BAD_RESPONSE',
          config,
          undefined,
          {
            config,
            headers: { 'content-type': 'application/json' },
            status: 503,
            statusText: 'Service Unavailable',
            data: new Blob(['{"success":false,"code":"HISTORY_UNAVAILABLE"}']),
          }
        )
      }
      return {
        config,
        headers: { 'content-type': 'text/csv' },
        status: 200,
        statusText: 'OK',
        data: new Blob(['"request_id"\r\n"one"\r\n']),
      }
    }
    await clickButton('Export CSV')
    assert.match(
      fixture.container.querySelector('[role="alert"]')?.textContent ?? '',
      /Usage export failed. Narrow the time range or retry./
    )
    assert.equal(download.blobs.length, 0)
    assert.equal(download.files.length, 0)
    await clickButton('Export CSV')
    assert.equal(reads, 2)
    assert.deepEqual(download.files, ['lmm-historical-usage.csv'])
    assert.equal(fixture.container.querySelector('[role="alert"]'), null)
  } finally {
    download.restore()
    await fixture.cleanup()
  }
})

for (const change of [
  'source',
  'view',
  'filters',
  'session',
  'unmount',
  'cancel',
] as const) {
  test(`historical export cancels on ${change} changes and never downloads a late file`, async () => {
    const fixture = await renderFilter(true)
    const download = captureDownloads()
    let unmounted = false
    let finish: (() => void) | undefined
    const pending = new Promise<void>((resolve) => {
      finish = resolve
    })
    let requestSignal: { readonly aborted: boolean } | undefined
    let reads = 0
    try {
      await clickButton('History test')
      const fallback = api.defaults.adapter
      assert.ok(typeof fallback === 'function')
      api.defaults.adapter = async (config) => {
        if (!config.url?.startsWith('/api/finance/export?')) {
          return fallback(config)
        }
        reads += 1
        requestSignal = config.signal
        await pending
        return {
          config,
          headers: { 'content-type': 'text/csv' },
          status: 200,
          statusText: 'OK',
          data: new Blob(['"request_id"\r\n"late-private-row"\r\n']),
        }
      }
      await clickButton('Export CSV')
      const loading = [...fixture.container.querySelectorAll('button')].find(
        (button) => button.textContent === 'Exporting usage...'
      )
      assert.ok(loading)
      assert.equal(loading.disabled, true)
      await act(async () => loading.click())
      assert.equal(reads, 1)
      if (change === 'cancel') await clickButton('Cancel export')
      if (change === 'source') await clickButton('Current test')
      if (change === 'view') await clickButton('Personal test')
      if (change === 'filters') {
        await act(async () => {
          await fixture.router.navigate({
            to: '/usage-logs/$section',
            params: { section: 'common' },
            search: { group: 'changed-filter' },
          })
        })
      }
      if (change === 'session') {
        await act(async () => {
          useAuthStore.setState((state) => ({
            auth: {
              ...state.auth,
              session: state.auth.session
                ? { ...state.auth.session, sid: 'replacement-session' }
                : null,
            },
          }))
        })
      }
      if (change === 'unmount') {
        await fixture.cleanup()
        unmounted = true
      }
      assert.equal(requestSignal?.aborted, true)
      await act(async () => finish?.())
      assert.equal(download.blobs.length, 0)
      assert.equal(download.files.length, 0)
      assert.equal(fixture.container.querySelector('[role="alert"]'), null)
    } finally {
      finish?.()
      download.restore()
      if (!unmounted) await fixture.cleanup()
    }
  })
}

test('the common route freezes its default time range for the list and a next-day export', async () => {
  const NativeDate = Date
  let now = new NativeDate('2026-10-30T23:30:00Z').getTime()
  class ClockDate extends NativeDate {
    constructor(value?: string | number) {
      super(value ?? now)
    }
    static now() {
      return now
    }
  }
  globalThis.Date = ClockDate as DateConstructor
  let fixture: Awaited<ReturnType<typeof renderFilter>> | undefined
  const download = captureDownloads()
  try {
    fixture = await renderFilter(true)
    await clickButton('History test')
    const applied = fixture.router.state.location.search
    assert.equal(typeof applied.startTime, 'number')
    assert.equal(applied.endTime, now + 3_600_000)
    assert.equal(applied.group, 'historical')
    const requests: URL[] = []
    api.defaults.adapter = async (config) => {
      const url = new URL(config.url ?? '', 'https://example.invalid')
      requests.push(url)
      return {
        config,
        headers: { 'content-type': 'text/csv' },
        status: 200,
        statusText: 'OK',
        data:
          url.pathname === '/api/finance/export'
            ? new Blob(['"request_id"\r\n"same-range"\r\n'])
            : {
                success: true,
                data: { page: 1, page_size: 20, total: 0, items: [] },
              },
      }
    }
    await readLogsPage({
      category: 'common',
      historical: true,
      isAdmin: true,
      params: buildApiParams({
        page: 1,
        pageSize: 20,
        searchParams: applied,
        isAdmin: true,
      }),
    })
    now += 24 * 3_600_000
    await clickButton('Export CSV')
    assert.deepEqual(
      requests.map((url) => url.pathname),
      ['/api/log', '/api/finance/export']
    )
    for (const field of ['start_timestamp', 'end_timestamp']) {
      assert.ok(requests[0]?.searchParams.has(field))
      assert.equal(
        requests[1]?.searchParams.get(field),
        requests[0]?.searchParams.get(field)
      )
    }
    assert.deepEqual(download.files, ['lmm-historical-usage.csv'])
  } finally {
    globalThis.Date = NativeDate
    download.restore()
    await fixture?.cleanup()
  }
})

test('opening imported history without dates never pins it to today', () => {
  const search = { source: 'historical' }
  assert.doesNotThrow(() =>
    UsageLogsRoute.options.beforeLoad?.({
      params: { section: 'common' },
      search,
    } as never)
  )
  const filters = buildApiParams({
    page: 1,
    pageSize: 20,
    searchParams: search,
    isAdmin: false,
    historical: true,
  })
  assert.equal(filters.start_timestamp, undefined)
  assert.equal(filters.end_timestamp, undefined)
})

test('time normalization preserves explicit common ranges and single bounds', () => {
  for (const search of [
    { startTime: 10, endTime: 20 },
    { startTime: 10 },
    { endTime: 20 },
  ] as const) {
    const applied = { ...search }
    assert.doesNotThrow(() =>
      UsageLogsRoute.options.beforeLoad?.({
        params: { section: 'common' },
        search: applied,
      } as never)
    )
    assert.deepEqual(applied, search)
  }
})

test('unsupported drawing and task sections return to common logs', () => {
  for (const section of ['drawing', 'task']) {
    assert.throws(
      () =>
        UsageLogsRoute.options.beforeLoad?.({
          params: { section },
          search: {},
        } as never),
      (error: unknown) => {
        assert.ok(isRedirect(error))
        assert.equal(error.options.to, '/usage-logs/$section')
        assert.deepEqual(error.options.params, { section: 'common' })
        return true
      }
    )
  }
})

for (const admin of [false, true]) {
  test(`native ${admin ? 'admin' : 'personal'} workbench applies request diagnostics to statistics and export`, async () => {
    const fixture = await renderFilter(admin)
    const download = captureDownloads()
    const search = {
      ...fixture.router.state.location.search,
      status: 'error',
      requestId: 'request-filter',
      upstreamRequestId: 'upstream-filter',
      minDurationMs: '2.5',
      maxDurationMs: '4000',
      sortOrder: 'asc' as const,
      ...(admin ? { channel: '42' } : {}),
    }
    try {
      await act(async () => {
        await fixture.router.navigate({
          to: '/usage-logs/$section',
          params: { section: 'common' },
          search,
        })
        await new Promise((resolve) => setTimeout(resolve, 30))
      })
      const upstream = fixture.container.querySelector<HTMLInputElement>(
        '[aria-label="Upstream Request ID"]'
      )
      assert.ok(upstream)
      assert.equal(upstream.value, 'upstream-filter')
      assert.equal(
        fixture.container.querySelector<HTMLInputElement>(
          '[aria-label="Minimum duration (ms)"]'
        )?.value,
        '2.5'
      )
      assert.equal(
        !!fixture.container.querySelector('[aria-label="Channel ID"]'),
        admin
      )
      const summary = fixture.requests
        .map((value) => new URL(value, 'https://example.invalid'))
        .reverse()
        .find((url) => url.searchParams.get('status') === 'error')
      assert.ok(summary)
      api.defaults.adapter = async (config) => {
        const url = new URL(config.url ?? '', 'https://example.invalid')
        assert.equal(
          url.pathname,
          `/core/v1/usage/${admin ? 'admin' : 'self'}/export.csv`
        )
        for (const field of [
          'status',
          'request_id',
          'upstream_request_id',
          'min_duration_ms',
          'max_duration_ms',
          'sort_order',
          'start_timestamp',
          'end_timestamp',
          'channel',
        ]) {
          assert.equal(
            url.searchParams.get(field),
            summary.searchParams.get(field),
            field
          )
        }
        return {
          config,
          headers: { 'content-type': 'text/csv' },
          status: 200,
          statusText: 'OK',
          data: new Blob(['request_id\r\nrequest-filter\r\n']),
        }
      }
      await clickButton('Export CSV')
      assert.deepEqual(download.files, ['lmm-native-usage.csv'])
    } finally {
      download.restore()
      await fixture.cleanup()
    }
  })
}

test('applying and resetting log filters retain the selected source, scope and page size', async () => {
  const fixture = await renderFilter(true)
  try {
    await clickButton('History test')
    await clickButton('Personal test')
    await act(async () => {
      await fixture.router.navigate({
        to: '/usage-logs/$section',
        params: { section: 'common' },
        search: {
          ...fixture.router.state.location.search,
          pageSize: 50,
          token: 'selected-key',
        },
      })
    })
    await clickButton('Search')
    assert.equal(fixture.router.state.location.search.source, 'historical')
    assert.equal(fixture.router.state.location.search.scope, 'self')
    assert.equal(fixture.router.state.location.search.pageSize, 50)
    await clickButton('Reset')
    assert.equal(fixture.router.state.location.search.source, 'historical')
    assert.equal(fixture.router.state.location.search.scope, 'self')
    assert.equal(fixture.router.state.location.search.pageSize, 50)
    assert.equal(fixture.router.state.location.search.token, undefined)
  } finally {
    await fixture.cleanup()
  }
})

test('an empty native result still allows an upstream request filter to be corrected', async () => {
  const fixture = await renderFilter(false, false, false, 0)
  try {
    const selector = 'input[aria-label="Upstream Request ID"]'
    const input = fixture.container.querySelector<HTMLInputElement>(selector)
    assert.ok(input)
    await act(async () => {
      const setValue = Object.getOwnPropertyDescriptor(
        HTMLInputElement.prototype,
        'value'
      )?.set
      assert.ok(setValue)
      setValue.call(input, 'corrected-id')
      input.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await press(input, 'Enter')
    assert.equal(
      fixture.router.state.location.search.upstreamRequestId,
      'corrected-id'
    )
    await clickButton('History test')
    assert.equal(fixture.container.querySelector(selector), null)
  } finally {
    await fixture.cleanup()
  }
})

test('copied log links retain applied diagnostics and exact strings without administrator-only filters in personal scope', async () => {
  const fixture = await renderFilter(true)
  const clipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard')
  const copied: string[] = []
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: {
      writeText: async (value: string) => {
        copied.push(value)
      },
    },
  })
  try {
    await clickButton('History test')
    await clickButton('Personal test')
    await act(async () => {
      await fixture.router.navigate({
        to: '/usage-logs/$section',
        params: { section: 'common' },
        search: {
          ...fixture.router.state.location.search,
          model: '9007199254740993',
          requestId: 'applied-request',
          username: 'another-user',
          channel: '42',
          page: 3,
          pageSize: 50,
        },
      })
    })
    await clickButton('Copy filter link')
    assert.equal(copied.length, 1)
    const { defaultParseSearch } = await import('@tanstack/react-router')
    const url = new URL(copied[0])
    const search = defaultParseSearch(url.search)
    assert.equal(url.pathname, '/usage-logs/common')
    const expected = Object.fromEntries(
      Object.entries(fixture.router.state.location.search).filter(
        ([key]) => key !== 'username' && key !== 'channel'
      )
    )
    // The router returns a null-prototype dictionary. Compare its own keys and values.
    assert.deepEqual(
      { ...search },
      {
        ...expected,
        model: '9007199254740993',
        requestId: 'applied-request',
        source: 'historical',
        scope: 'self',
        page: 3,
        pageSize: 50,
      }
    )
  } finally {
    if (clipboard) Object.defineProperty(navigator, 'clipboard', clipboard)
    else Reflect.deleteProperty(navigator, 'clipboard')
    await fixture.cleanup()
  }
})
