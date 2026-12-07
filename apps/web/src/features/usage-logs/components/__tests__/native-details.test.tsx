/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { after, test } from 'node:test'

import { Window } from 'happy-dom'

const dom = new Window({ url: 'http://localhost/' })
dom.document.write('<!doctype html><html><body></body></html>')
// Exercise request cancellation with the user's reduced-motion preference;
// happy-dom's native animation cancellation does not match browser promises.
const reducedMotion = dom.matchMedia('(prefers-reduced-motion)')
Object.defineProperty(reducedMotion, 'matches', { value: true })
const matchMedia = dom.matchMedia.bind(dom)
Object.defineProperty(dom, 'matchMedia', {
  value: (query: string) =>
    query.includes('prefers-reduced-motion')
      ? reducedMotion
      : matchMedia(query),
})
for (const key of [
  'window',
  'document',
  'navigator',
  'localStorage',
  'HTMLElement',
  'customElements',
  'CSSStyleSheet',
  'HTMLButtonElement',
  'SVGElement',
  'Node',
  'Element',
  'Event',
  'MouseEvent',
  'CustomEvent',
  'MutationObserver',
  'ResizeObserver',
  'requestAnimationFrame',
  'cancelAnimationFrame',
  'getComputedStyle',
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
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { DetailsDialog } = await import('../dialogs/details-dialog')
const { useCommonLogsColumns } = await import('../columns/common-logs-columns')
const { UsageLogsMobileList } = await import('../usage-logs-mobile-card')
const { flexRender, dataTableFeatures, useTable } = await import('@/lib/table')
const { usageLogSchema } = await import('../../data/schema')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')

const i18n = createInstance()
await i18n.use(initReactI18next).init({
  lng: 'en',
  fallbackLng: 'en',
  interpolation: { escapeValue: false },
  resources: { en: { translation: {} } },
})
const initialLog = usageLogSchema.parse({
  id: 1,
  user_id: 7,
  created_at: 1704067200,
  type: 2,
  content: '',
  request_id: 'request-current',
  model_name: 'model-a',
  state: 'settled',
  price_version: 'old-list-price',
})
const currentLog = {
  ...initialLog,
  price_version: 'current-price-v3',
  duration_ms: 1500.25,
  first_token_ms: 500.25,
  is_stream: true,
  completion_tokens: 100,
}

async function settle(predicate: () => boolean) {
  for (let index = 0; index < 60 && !predicate(); index += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 10))
    })
  }
  assert.ok(predicate())
}

function NativeFailureList({ log }: { log: typeof initialLog }) {
  const columns = useCommonLogsColumns(false).filter(
    (column) =>
      'accessorKey' in column &&
      (column.accessorKey === 'content' || column.accessorKey === 'created_at')
  )
  const table = useTable({ data: [log], columns, features: dataTableFeatures })
  return (
    <>
      <section data-view='desktop'>
        {table.getRowModel().rows[0].getVisibleCells().map((cell) => (
          <div key={cell.id}>
            {flexRender(cell.column.columnDef.cell, cell.getContext())}
          </div>
        ))}
      </section>
      <section data-view='mobile'>
        <UsageLogsMobileList table={table} logCategory='common' />
      </section>
    </>
  )
}

async function mount(listLog?: typeof initialLog) {
  useAuthStore.getState().auth.setUser({ id: 7, username: 'reader', role: 1 })
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  const container = document.createElement('div')
  document.body.append(container)
  const root = createRoot(container)
  await act(async () =>
    root.render(
      <I18nextProvider i18n={i18n}>
        <QueryClientProvider client={client}>
          {listLog ? (
            <NativeFailureList log={listLog} />
          ) : (
            <DetailsDialog
              open
              log={initialLog}
              isAdmin={false}
              onOpenChange={() => {}}
            />
          )}
        </QueryClientProvider>
      </I18nextProvider>
    )
  )
  return async () => {
    await act(async () => root.unmount())
    client.clear()
    container.remove()
    useAuthStore.getState().auth.reset('idle')
  }
}

test('opening a native log reads the current authorized receipt and its precise timings', async () => {
  const adapter = api.defaults.adapter
  const paths: string[] = []
  api.defaults.adapter = async (config) => {
    paths.push(config.url ?? '')
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: true, data: currentLog },
    }
  }
  const cleanup = await mount()
  try {
    await settle(
      () => document.body.textContent?.includes('current-price-v3') === true
    )
    assert.deepEqual(paths, [
      '/core/v1/usage/self/request?request_id=request-current',
    ])
    assert.doesNotMatch(document.body.textContent ?? '', /old-list-price/)
    assert.match(document.body.textContent ?? '', /500.25 ms/)
    assert.match(
      document.body.textContent ?? '',
      /Request throughput.*66\.7 t\/s/
    )
    assert.ok(document.querySelector('[aria-label="Copy Request ID"]'))
  } finally {
    await cleanup()
    api.defaults.adapter = adapter
  }
})

test('shows a live native request as active without a missing-receipt error', async () => {
  const adapter = api.defaults.adapter
  api.defaults.adapter = async (config) => ({
    config,
    headers: {},
    status: 200,
    statusText: 'OK',
    data: {
      success: true,
      data: {
        ...currentLog,
        type: 5,
        billing_basis: 'incomplete',
        state: 'streaming',
        outcome: null,
        request_result: null,
        settlement_status: 'pending',
        completion_tokens: null,
        content: 'Model request streaming; no final usage receipt',
      },
    },
  })
  const cleanup = await mount()
  try {
    await settle(
      () => document.body.textContent?.includes('In progress') === true
    )
    const details = document.body.textContent ?? ''
    assert.match(details, /Log Details\s*In progress/)
    assert.doesNotMatch(
      details,
      /Final usage receipt unavailable|no final usage receipt|Awaiting usage receipt|Upstream error/
    )
  } finally {
    await cleanup()
    api.defaults.adapter = adapter
  }
})

test('shows a rejected upstream request and its still-pending settlement separately', async () => {
  const adapter = api.defaults.adapter
  api.defaults.adapter = async (config) => ({
    config,
    headers: {},
    status: 200,
    statusText: 'OK',
    data: {
      success: true,
      data: {
        ...currentLog,
        type: 5,
        billing_basis: 'incomplete',
        state: 'reconcile',
        outcome: null,
        provider_http_status: 404,
        content: JSON.stringify({
          error: {
            code: 'model_not_found',
            message: 'Rejected user prompt secret-test',
          },
        }),
      },
    },
  })
  const cleanup = await mount()
  try {
    await settle(
      () =>
        document.body.textContent?.includes(
          'Final usage receipt unavailable'
        ) === true
    )
    const details = document.body.textContent ?? ''
    assert.match(details, /Reconciling/)
    assert.match(details, /404/)
    assert.match(details, /model_not_found/)
    assert.match(details, /Message withheld/)
    assert.match(details, /Awaiting usage receipt/)
    assert.match(details, /Request result · Error/)
    assert.match(details, /Retry or stop reasonNot recorded/)
    assert.ok(
      details.indexOf('Upstream error') <
        details.indexOf('Request and billing summary')
    )
    assert.doesNotMatch(details, /secret-test/)
    assert.doesNotMatch(details, /Model request reconcile/)
  } finally {
    await cleanup()
    api.defaults.adapter = adapter
  }
})

test('changing accounts aborts an open detail read and discards the old receipt', async () => {
  const adapter = api.defaults.adapter
  let release: (() => void) | undefined
  let oldSignal: AbortSignal | undefined
  const pending = new Promise<void>((resolve) => {
    release = resolve
  })
  api.defaults.adapter = async (config) => {
    if (config.authScope?.userId === 7) {
      oldSignal = config.signal as AbortSignal
      await pending
      return {
        config,
        headers: {},
        status: 200,
        statusText: 'OK',
        data: { success: true, data: currentLog },
      }
    }
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: false },
    }
  }
  const cleanup = await mount()
  try {
    await settle(() => oldSignal !== undefined)
    await act(async () =>
      useAuthStore
        .getState()
        .auth.setUser({ id: 8, username: 'next-reader', role: 1 })
    )
    await settle(
      () =>
        document.body.textContent?.includes(
          'Unable to load request details'
        ) === true
    )
    assert.equal(oldSignal?.aborted, true)
    await act(async () => release?.())
    assert.doesNotMatch(
      document.body.textContent ?? '',
      /current-price-v3|old-list-price/
    )
  } finally {
    release?.()
    await cleanup()
    api.defaults.adapter = adapter
  }
})

for (const [statusCode, result, summary] of [
  [429, 'error', 'Rate limit (429)'],
  [null, 'disconnected', 'Disconnected or cancelled'],
  [429, 'disconnected', 'Rate limit (429) · Disconnected or cancelled'],
  [502, 'disconnected', 'Upstream error · HTTP 502 · Disconnected or cancelled'],
] as const) {
  const log = usageLogSchema.parse({
    ...currentLog,
    type: 5,
    billing_basis: 'incomplete',
    state: 'reconcile',
    outcome: null,
    request_result: result,
    settlement_status: 'pending',
    provider_http_status: statusCode,
    status_code: statusCode,
    content: 'Model request reconcile; no final usage receipt',
  })

  test(`lists ${statusCode ?? 'no status'} ${result} diagnostics on desktop and mobile`, async () => {
    const cleanup = await mount(log)
    try {
      for (const view of ['desktop', 'mobile']) {
        const text =
          document.querySelector(`[data-view=${view}]`)?.textContent ?? ''
        assert.ok(text.includes(summary))
        assert.match(text, /Final usage receipt unavailable/)
        assert.match(text, /Reconciling/)
        assert.doesNotMatch(text, /Model request reconcile/)
      }
    } finally {
      await cleanup()
    }
  })

  test(`shows ${statusCode ?? 'no status'} ${result} diagnostics while preserving unknown settlement`, async () => {
    const adapter = api.defaults.adapter
    api.defaults.adapter = async (config) => ({
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: {
        success: true,
        data: log,
      },
    })
    const cleanup = await mount()
    try {
      await settle(
        () =>
          document.querySelector('[role="dialog"]')?.textContent?.includes(summary) ===
          true
      )
      const details = document.querySelector('[role="dialog"]')?.textContent ?? ''
      assert.ok(details.includes(summary))
      assert.match(details, /Final usage receipt unavailable/)
      assert.match(details, /Reconciling/)
      assert.match(details, /Awaiting usage receipt/)
      assert.doesNotMatch(details, /Model request reconcile/)
    } finally {
      await cleanup()
      api.defaults.adapter = adapter
    }
  })
}
