/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */

import assert from 'node:assert/strict'
import { after, afterEach, test } from 'node:test'

import { Window } from 'happy-dom'

import type { AuthUser } from '@/stores/auth-store'

const dom = new Window({ url: 'http://localhost/' })
for (const key of [
  'window',
  'document',
  'navigator',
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
const { createRootRoute, createRouter, createMemoryHistory, RouterProvider } =
  await import('@tanstack/react-router')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { SidebarProvider } = await import('@/components/ui/sidebar')
const { useAuthStore } = await import('@/stores/auth-store')
const { DEFAULT_CURRENCY_CONFIG, useSystemConfigStore } =
  await import('@/stores/system-config-store')
const { mapStatusDataToConfig } = await import('@/hooks/use-system-config')
const { AccountBalanceBadge } = await import('./account-balance-badge')
const { ConsoleBalanceEntry } = await import('./console-navigation')
const originalUser = useAuthStore.getState().auth.user
const originalConfig = useSystemConfigStore.getState().config
const i18n = createInstance()
await i18n.use(initReactI18next).init({
  lng: 'en',
  resources: { en: { translation: {} } },
})
let dispose: (() => Promise<void>) | undefined

afterEach(async () => {
  await dispose?.()
  dispose = undefined
  useAuthStore.getState().auth.setUser(originalUser)
  useSystemConfigStore.setState({ config: originalConfig })
  document.body.replaceChildren()
})
after(() => dom.close())

async function mount(
  projection: boolean | undefined,
  quota: number,
  overrides: Partial<AuthUser> = {}
) {
  useSystemConfigStore.setState({
    config: {
      ...originalConfig,
      currency: {
        ...DEFAULT_CURRENCY_CONFIG,
        currencyUnit: 'credit',
        creditsPerUsd: 500000,
        creditsPerUsdExact: '500000',
      },
    },
  })
  useAuthStore.getState().auth.setUser({
    id: 905,
    username: 'synthetic-balance-user',
    role: 1,
    quota,
    financial_projection_available: projection,
    usage_projection_available: false,
    setting: JSON.stringify({ wallet_display_currency: 'USD' }),
    ...overrides,
  })
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  const route = createRootRoute({
    component: () => (
      <SidebarProvider>
        <AccountBalanceBadge compactMobile />
        <div data-testid='console-balance'>
          <ConsoleBalanceEntry />
        </div>
      </SidebarProvider>
    ),
  })
  const router = createRouter({
    routeTree: route,
    history: createMemoryHistory({ initialEntries: ['/'] }),
  })
  await router.load()
  const container = document.createElement('div')
  document.body.append(container)
  const root = createRoot(container)
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <I18nextProvider i18n={i18n}>
          <RouterProvider router={router} />
        </I18nextProvider>
      </QueryClientProvider>
    )
  )
  dispose = async () => {
    await act(async () => root.unmount())
    client.clear()
  }
  return container
}

for (const quota of [0, 5_000_000]) {
  test(`unavailable financial projection hides the ${quota} placeholder in header and sidebar without removing wallet links`, async () => {
    const container = await mount(false, quota)
    assert.equal(
      container
        .querySelector('[data-testid="mobile-account-balance"]')
        ?.getAttribute('aria-label'),
      'Balance: Unknown · Wallet'
    )
    assert.match(
      container.querySelector('[data-testid="account-balance-badge"]')
        ?.textContent ?? '',
      /Unknown/
    )
    assert.match(
      container.querySelector('[data-testid="console-balance"]')?.textContent ??
        '',
      /Unknown/
    )
    const help = container.querySelector('button[aria-label="Wallet balance"]')
    assert.ok(help)
    assert.ok(help.querySelector('svg[aria-hidden="true"]'))
    assert.doesNotMatch(container.textContent ?? '', /USD|TOKENS|≈/)
    const links = [...container.querySelectorAll('a')]
    assert.equal(links.length, 4)
    assert.ok(links.every((link) => link.getAttribute('href') === '/wallet'))
  })
}

for (const [quota, expected] of [
  [720, '720 Credits'],
  [-70, '-70 Credits'],
  [0, '0 Credits'],
  [Number.MAX_SAFE_INTEGER + 1, 'Unknown'],
] as const) {
  test(`native wallet ${quota} stays signed raw credits in the header and sidebar, never legacy USD`, async () => {
    const container = await mount(true, quota, {
      wallet_unit: 'core_credit',
      wallet_money_available: false,
    })
    assert.equal(
      container
        .querySelector('[data-testid="mobile-account-balance"]')
        ?.getAttribute('aria-label'),
      `Balance: ${expected} · Wallet`
    )
    assert.ok(
      container
        .querySelector('[data-testid="account-balance-badge"]')
        ?.textContent?.includes(expected)
    )
    assert.ok(
      container
        .querySelector('[data-testid="console-balance"]')
        ?.textContent?.includes(expected)
    )
    assert.doesNotMatch(container.textContent ?? '', /USD|Top up/)
  })
}

for (const projection of [undefined, true]) {
  test(`financial projection ${projection === undefined ? 'legacy undefined' : 'true'} does not infer a legacy balance without a native wallet unit`, async () => {
    const container = await mount(projection, 5_000_000)
    assert.equal(
      container
        .querySelector('[data-testid="mobile-account-balance"]')
        ?.getAttribute('aria-label'),
      'Balance: Unknown · Wallet'
    )
    assert.match(
      container.querySelector('[data-testid="account-balance-badge"]')
        ?.textContent ?? '',
      /Unknown/
    )
    assert.ok(
      container
        .querySelector('[data-testid="console-balance"]')
        ?.textContent?.includes('Unknown')
    )
    assert.doesNotMatch(container.textContent ?? '', /USD|Top up/)
  })
}

test('declared current rates make compact reference values while keeping exact credits in accessible labels', async () => {
  const container = await mount(true, 8065639, {
    wallet_unit: 'core_credit',
    wallet_money_available: false,
    wallet_money_basis: 'unknown',
    setting: JSON.stringify({ wallet_display_currency: 'CNY' }),
  })
  await act(async () => {
    useSystemConfigStore.getState().setConfig(
      mapStatusDataToConfig({
        currency_unit: 'credit',
        credit_unit_schema_version: 2,
        credits_per_usd: 500000,
        credits_per_usd_exact: '500000',
        ledger_quota_per_usd: 500000,
        ledger_quota_per_usd_exact: '500000',
        quota_unit: 'LEDGER_QUOTA',
        cny_per_usd: '6.700304',
      })
    )
  })
  for (const testid of [
    'mobile-account-balance',
    'account-balance-badge',
    'console-balance',
  ]) {
    const element = container.querySelector(`[data-testid="${testid}"]`)
    assert.ok(element)
    assert.match(element.textContent ?? '', /Reference value/)
    assert.match(element.textContent ?? '', /≈ 108\.08 CNY/)
    assert.doesNotMatch(element.textContent ?? '', /8,065,639/)
    const labelled = element.hasAttribute('aria-label')
      ? element
      : element.querySelector('[aria-label*="8,065,639 Credits"]')
    assert.match(
      labelled?.getAttribute('aria-label') ?? '',
      /8,065,639 Credits/
    )
  }
  const user = useAuthStore.getState().auth.user
  assert.ok(user)
  for (const [currency, expected] of [
    ['CREDIT', '8,065,639 Credits'],
    ['USD', '≈ 16.13 USD'],
  ] as const) {
    await act(async () => {
      useAuthStore.getState().auth.setUser({
        ...user,
        setting: JSON.stringify({ wallet_display_currency: currency }),
      })
    })
    for (const testid of [
      'mobile-account-balance',
      'account-balance-badge',
      'console-balance',
    ]) {
      const element = container.querySelector(`[data-testid="${testid}"]`)
      assert.ok(element)
      const balanceText = element.textContent ?? ''
      assert.ok(balanceText.includes(expected))
      if (currency === 'CREDIT') {
        assert.doesNotMatch(balanceText, /≈|USD|CNY|Reference value/)
      }
    }
  }
  assert.equal(useAuthStore.getState().auth.user?.wallet_money_available, false)
})
