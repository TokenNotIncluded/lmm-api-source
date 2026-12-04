/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.
*/
import assert from 'node:assert/strict'
import { after, afterEach, test } from 'node:test'

import { Window } from 'happy-dom'

const domWindow = new Window({ url: 'https://console.example.test/' })
domWindow.document.write(
  '<!doctype html><html><head></head><body></body></html>'
)
Object.defineProperty(domWindow.document, 'compatMode', {
  configurable: true,
  value: 'CSS1Compat',
})
for (const key of [
  'window',
  'document',
  'navigator',
  'history',
  'location',
  'HTMLElement',
  'HTMLButtonElement',
  'SVGElement',
  'Node',
  'Element',
  'Event',
  'MouseEvent',
  'PointerEvent',
  'FocusEvent',
  'CustomEvent',
  'MutationObserver',
  'ResizeObserver',
  'requestAnimationFrame',
  'cancelAnimationFrame',
  'getComputedStyle',
  'scrollTo',
] as const) {
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: domWindow[key],
  })
}

const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { QueryClient, QueryClientProvider } =
  await import('@tanstack/react-query')
const { createRootRoute, createRouter, createMemoryHistory, RouterProvider } =
  await import('@tanstack/react-router')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { SidebarProvider } = await import('@/components/ui/sidebar')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const { AppHeader } = await import('./app-header')

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })
const i18n = createInstance()
await i18n.use(initReactI18next).init({
  lng: 'en',
  resources: { en: { translation: {} } },
})
const originalGet = api.get

afterEach(() => {
  api.get = originalGet
  useAuthStore.getState().auth.setUser(null)
  document.body.replaceChildren()
})
after(() => domWindow.close())

async function renderHeader(
  width: number,
  assistantEnabled = true,
  headerOptions: { showStore?: boolean; showNotifications?: boolean } = {}
) {
  Object.defineProperty(window, 'innerWidth', {
    configurable: true,
    value: width,
  })
  window.matchMedia = ((query: string) => ({
    matches: query.includes('min-width: 1280px') ? width >= 1280 : width < 768,
    media: query,
    onchange: null,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    addListener: () => undefined,
    removeListener: () => undefined,
    dispatchEvent: () => false,
  })) as typeof window.matchMedia
  api.get = (async (url: string) => ({
    data: {
      success: true,
      data:
        url === '/api/status'
          ? { assistant: { enabled: assistantEnabled } }
          : url === '/api/ratio-notifications'
            ? []
            : '',
    },
  })) as typeof api.get
  useAuthStore.getState().auth.setUser(
    JSON.parse(
      JSON.stringify({
        id: 7,
        username: 'mobile-user',
        role: 1,
        quota: 125000000,
        developer_access_granted: true,
      })
    )
  )
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  const route = createRootRoute({
    component: () => (
      <SidebarProvider>
        <AppHeader
          showBrand={false}
          showTopNav={false}
          showLanguageSwitcher={false}
          showConfigDrawer={false}
          showProfileDropdown={false}
          showNotifications={false}
          leftContent={<span>Users</span>}
          {...headerOptions}
        />
      </SidebarProvider>
    ),
  })
  const router = createRouter({
    routeTree: route,
    history: createMemoryHistory({ initialEntries: ['/'] }),
  })
  const container = document.createElement('div')
  document.body.append(container)
  const root = createRoot(container)
  await act(async () => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <RouterProvider router={router} />
        </I18nextProvider>
      </QueryClientProvider>
    )
    await new Promise((resolve) => setTimeout(resolve, 30))
  })
  await act(async () => new Promise((resolve) => setTimeout(resolve, 30)))
  return {
    container,
    cleanup: async () => {
      await act(async () => root.unmount())
      queryClient.clear()
    },
  }
}

test('the header retains the wallet and omits the AI assistant', async () => {
  const rendered = await renderHeader(390)
  try {
    assert.equal(
      rendered.container.querySelector(
        '[data-testid="header-assistant-launcher"]'
      ),
      null
    )
    assert.ok(rendered.container.querySelector('a[href="/wallet"]'))
  } finally {
    await rendered.cleanup()
  }
})

test('the shop link stays named and reachable', async () => {
  const rendered = await renderHeader(390, false)
  try {
    const shop = rendered.container.querySelector<HTMLAnchorElement>(
      '[data-testid="header-store-link"]'
    )
    assert.ok(shop)
    assert.equal(shop.getAttribute('href'), '/store')
    assert.equal(shop.getAttribute('aria-label'), 'Open shop')
    assert.equal(shop.tagName, 'A')
  } finally {
    await rendered.cleanup()
  }
})

for (const width of [320, 640, 767]) {
  test(`the ${width}px header groups secondary controls without hiding the wallet`, async () => {
    const rendered = await renderHeader(width, true, {
      showNotifications: true,
    })
    try {
      const trigger = rendered.container.querySelector<HTMLButtonElement>(
        '[data-testid="header-more-actions"]'
      )
      assert.ok(trigger)
      assert.equal(trigger.getAttribute('aria-expanded'), 'false')
      assert.ok(
        rendered.container.querySelector(
          '[data-testid="mobile-account-balance"]'
        )
      )
      assert.equal(
        rendered.container.querySelector('[data-testid="header-store-link"]'),
        null
      )
      await act(async () => trigger.click())
      assert.equal(trigger.getAttribute('aria-expanded'), 'true')
      const menu = document.querySelector('[data-testid="header-tools-menu"]')
      assert.ok(menu)
      const shop = menu.querySelector<HTMLAnchorElement>(
        '[data-testid="header-store-link"]'
      )
      assert.ok(shop)
      assert.equal(shop.getAttribute('href'), '/store')
      const notifications = menu.querySelector<HTMLButtonElement>(
        '[data-testid="header-tool-notifications"] button'
      )
      assert.ok(notifications)
      await act(async () => notifications.click())
      assert.equal(notifications.getAttribute('aria-expanded'), 'true')
      // Opening a controlled child rerenders AppHeader with a new dismiss callback.
      // That callback change must not be treated as the menu unmounting.
      await act(async () => new Promise((resolve) => setTimeout(resolve, 30)))
      assert.equal(notifications.getAttribute('aria-expanded'), 'true')
      await act(async () => notifications.click())
      assert.equal(notifications.getAttribute('aria-expanded'), 'false')
      // Test dismissal without issuing a request or requiring a store route fixture.
      shop.addEventListener('click', (event) => event.preventDefault())
      await act(async () => shop.click())
      assert.equal(trigger.getAttribute('aria-expanded'), 'false')
    } finally {
      await rendered.cleanup()
    }
  })
}

test('the desktop header leaves secondary controls directly available', async () => {
  const rendered = await renderHeader(1440, true, {
    showNotifications: true,
  })
  try {
    assert.equal(
      rendered.container.querySelector('[data-testid="header-more-actions"]'),
      null
    )
    assert.ok(
      rendered.container.querySelector('[data-testid="header-store-link"]')
    )
  } finally {
    await rendered.cleanup()
  }
})

test('disabled secondary controls do not create an empty more menu', async () => {
  const rendered = await renderHeader(390, true, { showStore: false })
  try {
    assert.equal(
      rendered.container.querySelector('[data-testid="header-more-actions"]'),
      null
    )
    assert.equal(
      rendered.container.querySelector('[data-testid="header-store-link"]'),
      null
    )
  } finally {
    await rendered.cleanup()
  }
})
