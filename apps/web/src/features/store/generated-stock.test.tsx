/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { after, afterEach, test } from 'node:test'

import { Window } from 'happy-dom'

const dom = new Window({ url: 'https://shop.example.test/store/manage' })
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'HTMLAnchorElement',
  'HTMLInputElement',
  'Element',
  'Node',
  'Event',
  'MouseEvent',
  'CustomEvent',
  'getComputedStyle',
  'MutationObserver',
  'requestAnimationFrame',
  'cancelAnimationFrame',
] as const) {
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: dom[key],
  })
}
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })

const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const { StoreGeneratedStock } = await import('./generated-stock')
const i18n = createInstance()
await i18n
  .use(initReactI18next)
  .init({ lng: 'en', resources: { en: { translation: {} } } })

const original = api.post
const originalWrite = navigator.clipboard.writeText
const originalCreate = URL.createObjectURL
const originalRevoke = URL.revokeObjectURL
const originalClick = HTMLAnchorElement.prototype.click
let root: ReturnType<typeof createRoot> | undefined
let refreshes = 0
const minted = ['SYNTHETIC-STOCK-A', 'SYNTHETIC-STOCK-B']
const requestPath =
  '/api/store/products/example/variants/codes/inventory/generate'

function button(name: string) {
  const found = [
    ...document.querySelectorAll<HTMLButtonElement>('button'),
  ].find((item) => item.textContent?.trim() === name)
  assert.ok(found, name)
  return found
}
async function click(element: HTMLElement) {
  await act(async () => {
    element.click()
  })
}
async function mount() {
  useAuthStore.getState().auth.setBundle({
    user: { id: 7, username: 'synthetic-owner', role: 1 },
    access_token: 'synthetic-session-token',
    token_type: 'Bearer',
    access_expires_at: 4102444800,
    session: {
      sid: 'synthetic-session',
      current: true,
      login_method: 'password',
      ip: null,
      user_agent: null,
      created_at: 1,
      last_active_at: 1,
      expires_at: 4102444800,
    },
  })
  const host = document.createElement('div')
  document.body.append(host)
  root = createRoot(host)
  const onBusyChange = () => {}
  await act(async () => {
    root?.render(
      <I18nextProvider i18n={i18n}>
        <StoreGeneratedStock
          productId='example'
          variantId='codes'
          userId={7}
          sessionId='synthetic-session'
          disabled={false}
          onBusyChange={onBusyChange}
          onAdded={async () => {
            refreshes++
          }}
        />
      </I18nextProvider>
    )
  })
  const quantity = document.querySelector<HTMLInputElement>(
    'input[type="number"]'
  )
  assert.ok(quantity)
  await act(async () => {
    Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      'value'
    )?.set?.call(quantity, '2')
    quantity.dispatchEvent(new Event('input', { bubbles: true }))
  })
  return quantity
}

afterEach(async () => {
  await act(async () => root?.unmount())
  root = undefined
  api.post = original
  navigator.clipboard.writeText = originalWrite
  URL.createObjectURL = originalCreate
  URL.revokeObjectURL = originalRevoke
  HTMLAnchorElement.prototype.click = originalClick
  useAuthStore.getState().auth.reset('complete')
  window.sessionStorage.clear()
  window.localStorage.clear()
  refreshes = 0
  document.body.replaceChildren()
})
after(() => dom.happyDOM.abort())

test('only a fresh generation exposes explicit copy and export, then discards the plaintext', async () => {
  const writes: unknown[] = []
  api.post = (async (
    path: string,
    body: unknown,
    opts: { skipAuthRefresh: boolean }
  ) => {
    assert.equal(path, requestPath)
    assert.equal(opts.skipAuthRefresh, true)
    writes.push(body)
    return {
      data: {
        success: true,
        data: { added: 2, generated: true, items: minted },
      },
    }
  }) as typeof api.post
  await mount()
  assert.equal(document.querySelector('textarea'), null)
  await click(button('Generate stock codes'))
  const payload = writes[0] as { count: number; request_key: string }
  assert.equal(writes.length, 1)
  assert.equal(payload.count, 2)
  assert.match(payload.request_key, /^[0-9a-f-]{36}$/)
  assert.equal(refreshes, 1)
  assert.equal(document.querySelector('textarea')?.value, minted.join('\n'))
  let clipboard = ''
  navigator.clipboard.writeText = async (value) => {
    clipboard = value
  }
  let exported: Blob | undefined
  let filename: string | undefined
  URL.createObjectURL = (blob) => {
    assert.ok(blob instanceof Blob)
    exported = blob
    return 'blob:https://shop.example.test/synthetic'
  }
  URL.revokeObjectURL = () => {}
  HTMLAnchorElement.prototype.click = function () {
    filename = this.download
  }
  await click(button('Copy generated codes'))
  await click(button('Export generated codes'))
  assert.equal(clipboard, minted.join('\n'))
  assert.equal(filename, 'activation-keys.txt')
  assert.equal(await exported?.text(), [...minted, ''].join('\n'))
  for (const storage of [window.localStorage, window.sessionStorage]) {
    const stored = Array.from({ length: storage.length }, (_, index) =>
      storage.getItem(storage.key(index) ?? '')
    ).join(' ')
    assert.doesNotMatch(stored, /SYNTHETIC-STOCK/)
  }
  await click(button('Done'))
  assert.equal(document.querySelector('textarea'), null)
  assert.doesNotMatch(
    document.body.textContent ?? '',
    /Copy generated codes|Export generated codes/
  )
})

test('uncertain generation retries the same key and never reveals a replay response', async () => {
  const writes: unknown[] = []
  api.post = (async (_path: string, body: unknown) => {
    writes.push(body)
    if (writes.length === 1) throw new Error('No response')
    return {
      data: {
        success: true,
        data: { added: 2, generated: false, items: minted },
      },
    }
  }) as typeof api.post
  const quantity = await mount()
  await click(button('Generate stock codes'))
  assert.equal(quantity.disabled, true)
  await click(button('Retry the same generation'))
  assert.equal(writes.length, 2)
  assert.deepEqual(writes[1], writes[0])
  assert.match(document.body.textContent ?? '', /cannot be displayed again/i)
  assert.equal(document.querySelector('textarea'), null)
})

test('leaving and reentering the page discards any earlier plaintext result', async () => {
  api.post = (async () => ({
    data: { success: true, data: { added: 2, generated: true, items: minted } },
  })) as typeof api.post
  await mount()
  await click(button('Generate stock codes'))
  assert.equal(document.querySelector('textarea')?.value, minted.join('\n'))
  await act(async () => {
    window.dispatchEvent(new window.Event('pagehide'))
    window.dispatchEvent(new window.Event('pageshow'))
  })
  assert.equal(document.querySelector('textarea'), null)
  assert.doesNotMatch(
    document.body.textContent ?? '',
    /Copy generated codes|Export generated codes/
  )
})
