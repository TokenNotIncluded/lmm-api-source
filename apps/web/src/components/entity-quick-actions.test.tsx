/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { after, test } from 'node:test'

import { Window } from 'happy-dom'

const dom = new Window({ url: 'https://console.example.test/' })
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'HTMLButtonElement',
  'Node',
  'Element',
  'Event',
  'MouseEvent',
  'KeyboardEvent',
  'MutationObserver',
  'getComputedStyle',
  'requestAnimationFrame',
  'cancelAnimationFrame',
] as const) {
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: dom[key],
  })
}
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })
Object.defineProperty(globalThis, 'scrollTo', { configurable: true, value: () => {} })
const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { createMemoryHistory, createRootRoute, createRoute, createRouter, Outlet, RouterProvider } =
  await import('@tanstack/react-router')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { EntityQuickActions } = await import('./entity-quick-actions')

after(() => dom.close())

test('usage model opens with full label and a filter for its original value', async () => {
  const model = 'vendor/model-with-a-long-name-2026-12-19'
  const label = 'vendor/model-with-a-long-name-2026-12-19 (preview)'
  const i18n = createInstance()
  await i18n.use(initReactI18next).init({ lng: 'en', resources: {} })
  const top = createRootRoute({ component: Outlet })
  const dashboard = createRoute({
    getParentRoute: () => top,
    path: '/',
    component: () => <EntityQuickActions kind='model' value={model} label={label} />,
  })
  const logs = createRoute({
    getParentRoute: () => top,
    path: '/usage-logs/$section',
    component: () => <p>Logs</p>,
  })
  const router = createRouter({
    routeTree: top.addChildren([dashboard, logs]),
    history: createMemoryHistory({ initialEntries: ['/'] }),
    defaultPendingMs: 0,
    defaultPendingMinMs: 0,
  })
  const host = document.createElement('div')
  document.body.append(host)
  const root = createRoot(host)
  try {
    await act(async () => {
      await router.load()
      root.render(
        <I18nextProvider i18n={i18n}>
          <RouterProvider router={router} />
        </I18nextProvider>
      )
    })
    const trigger = host.querySelector('button')
    assert.ok(trigger)
    assert.equal(document.querySelector('[data-slot=dropdown-menu-label]'), null)
    await act(async () => {
      trigger.focus()
      trigger.click()
    })
    const menu = document.querySelector('[data-slot=dropdown-menu-content]')
    assert.ok(menu)
    assert.equal(menu.querySelector('[data-slot=dropdown-menu-label]')?.textContent, label)
    assert.match(menu.textContent ?? '', /Copy model name/)
    assert.doesNotMatch(menu.textContent ?? '', /View logs/)
    const link = menu.querySelector('a')
    assert.equal(link?.textContent, 'Filter by this model')
    const target = new URL(link?.getAttribute('href') ?? '/', 'https://console.example.test')
    assert.equal(target.pathname, '/usage-logs/common')
    assert.equal(target.searchParams.get('model'), model)
  } finally {
    await act(async () => root.unmount())
    host.remove()
  }
})
