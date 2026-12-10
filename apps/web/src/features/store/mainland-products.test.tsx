/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { after, afterEach, test } from 'node:test'

import { Window } from 'happy-dom'
import type React from 'react'

const dom = new Window({ url: 'https://store.example.test/store/review' })
dom.document.write('<!doctype html><html><body></body></html>')
Object.defineProperty(dom.document, 'compatMode', {
  configurable: true,
  value: 'CSS1Compat',
})
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'HTMLInputElement',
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
  'matchMedia',
  'customElements',
  'CSSStyleSheet',
  'localStorage',
] as const) {
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: dom[key],
  })
}
Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', {
  configurable: true,
  value: true,
})
const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { QueryClient, QueryClientProvider } =
  await import('@tanstack/react-query')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { api } = await import('@/lib/api')
const { MainlandProducts } = await import('./mainland-products')
const i18n = createInstance()
await i18n
  .use(initReactI18next)
  .init({ lng: 'en', resources: { en: { translation: {} } } })
const original = { get: api.get, put: api.put, post: api.post }
const result = (data: unknown) => ({ data: { success: true, data } })
let root: ReturnType<typeof createRoot> | undefined
let client: InstanceType<typeof QueryClient> | undefined
async function render(node: React.ReactNode) {
  document.body.innerHTML = '<main></main>'
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  client = queryClient
  const main = document.querySelector('main')
  assert.ok(main)
  const renderRoot = createRoot(main)
  root = renderRoot
  await act(async () => {
    renderRoot.render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>{node}</I18nextProvider>
      </QueryClientProvider>
    )
  })
  await settle()
}
async function settle() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 40))
  })
}
afterEach(async () => {
  await act(async () => root?.unmount())
  root = undefined
  client?.clear()
  Object.assign(api, original)
})
after(() => dom.happyDOM.abort())

const path = '/api/store/admin/mainland-products'
const product = {
  id: 'itemA',
  seller_id: 5,
  title: 'Notebook',
  status: 'published',
  visibility: 'public',
  payment_methods: ['balance'],
  trading_paused: false,
}
const wallet = {
  ...product,
  id: 'wallet-topup',
  record_kind: 'wallet_topup',
  payment_methods: [],
}
function button(label: string) {
  const b = Array.from(document.querySelectorAll('button')).find((el) =>
    el.textContent?.startsWith(label)
  )
  assert.ok(b, label)
  return b
}
async function click(target: HTMLElement | string) {
  const el = typeof target === 'string' ? button(target) : target
  await act(async () => el.click())
  await settle()
}
function checkbox(id: string) {
  const row = Array.from(document.querySelectorAll('label')).find((el) =>
    el.textContent?.includes(id)
  )
  const box = row?.querySelector<HTMLInputElement>('input[type=checkbox]')
  assert.ok(box, id)
  return box
}
async function mount() {
  await render(<MainlandProducts userId={9} />)
  await click('Mainland store allowlist')
}
test('manual choices survive pagination, collapse and empty searches, including explicit removal of delisted IDs', async () => {
  const updates: unknown[] = []
  let reads = 0
  api.get = (async (
    url: string,
    config: { params: { q: string; offset: number } }
  ) => {
    reads++
    if (url === path) {
      return result({ product_ids: ['offsite'], revision: 'r0' })
    }
    assert.equal(url, '/api/store/products')
    const { q, offset } = config.params
    if (q === 'nothing') return result({ items: [], has_more: false })
    if (offset === 24) return result({ items: [wallet], has_more: false })
    return result({
      items: [
        product,
        { ...product, id: 'testcopy', test_mode: true },
        { ...product, id: 'restricted', visibility: 'registered' },
        { ...product, id: 'unpublished', status: 'pending' },
        { ...product, id: 'paused', trading_paused: true },
        { ...product, id: 'unsupported', record_kind: 'native' },
      ],
      has_more: true,
    })
  }) as typeof api.get
  api.put = (async (url: string, body: { product_ids: string[] }) => {
    updates.push({ url, body })
    return result({ product_ids: body.product_ids, revision: 'r1' })
  }) as typeof api.put
  await render(<MainlandProducts userId={9} />)
  assert.equal(reads, 0)
  await click('Mainland store allowlist')
  assert.equal(document.querySelectorAll('input[type=checkbox]').length, 1)
  assert.equal(button('Save changes').disabled, true)
  await click(checkbox('itemA'))
  await click('Next page')
  await click(checkbox('wallet-topup'))
  await click('Mainland store allowlist')
  await click('Mainland store allowlist')
  assert.equal(checkbox('wallet-topup').checked, true)
  const field = document.querySelector<HTMLInputElement>('input[type=search]')
  assert.ok(field)
  await act(async () => {
    Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      'value'
    )?.set?.call(field, 'nothing')
    field.dispatchEvent(new Event('input', { bubbles: true }))
  })
  await click('Search')
  assert.match(document.body.textContent ?? '', /No products found/)
  assert.match(document.body.textContent ?? '', /Selected 3 \/ 64/)
  assert.deepEqual(updates, [])
  await click('Save changes')
  assert.deepEqual(updates, [
    {
      url: path,
      body: {
        revision: 'r0',
        product_ids: ['offsite', 'itemA', 'wallet-topup'],
      },
    },
  ])
  const remove = document.querySelector<HTMLButtonElement>(
    '[aria-label="Remove offsite"]'
  )
  assert.ok(remove)
  await click(remove)
  await click('Save changes')
  assert.deepEqual(updates[1], {
    url: path,
    body: { revision: 'r1', product_ids: ['itemA', 'wallet-topup'] },
  })
})
test('a conflicting revision blocks a second save until the admin loads the newer selection', async () => {
  let conflicts = 0
  api.get = (async (url: string) =>
    result(
      url === path
        ? {
            product_ids: conflicts ? ['wallet-topup'] : [],
            revision: conflicts ? 'r2' : '0',
          }
        : { items: [product, wallet] }
    )) as typeof api.get
  api.put = (async () => {
    conflicts++
    throw { response: { status: 409, data: { success: false } } }
  }) as typeof api.put
  await mount()
  await click(checkbox('itemA'))
  await click('Save changes')
  assert.equal(button('Save changes').disabled, true)
  assert.match(document.body.textContent ?? '', /Configuration changed/)
  await click('Reload')
  assert.equal(checkbox('itemA').checked, false)
  assert.equal(checkbox('wallet-topup').checked, true)
  assert.equal(button('Save changes').disabled, true)
  assert.equal(conflicts, 1)
})
test('unreadable settings are never treated as an empty selection', async () => {
  let reads = 0
  api.get = (async () => {
    reads++
    return result({ revision: '0', product_ids: null })
  }) as typeof api.get
  await mount()
  assert.match(document.body.textContent ?? '', /Store request failed/)
  assert.doesNotMatch(document.body.textContent ?? '', /Save changes/)
  assert.equal(reads, 1)
})
test('the limit blocks only additional products and allows explicit removal', async () => {
  const ids = Array.from({ length: 63 }, (_, i) => `id-${i}`).concat('itemA')
  api.get = (async (url: string) =>
    result(
      url === path
        ? { product_ids: ids, revision: 'rev' }
        : { items: [product, wallet] }
    )) as typeof api.get
  await mount()
  await click(checkbox('wallet-topup'))
  assert.equal(checkbox('wallet-topup').checked, false)
  await click(checkbox('itemA'))
  await click(checkbox('wallet-topup'))
  assert.equal(checkbox('wallet-topup').checked, true)
  assert.equal(button('Save changes').disabled, false)
})
