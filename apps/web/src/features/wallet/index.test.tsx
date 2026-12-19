/*
Copyright (C) 2023-2026 QuantumNous

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program. If not, see <https://www.gnu.org/licenses/>.

For commercial licensing, please contact support@quantumnous.com
*/
import assert from 'node:assert/strict'
import { after, afterEach, test } from 'node:test'

import { AxiosError, type InternalAxiosRequestConfig } from 'axios'
import { Window } from 'happy-dom'
import type React from 'react'

import type { AuthUser } from '@/stores/auth-store'

const domWindow = new Window({
  url: 'https://console.example.test/wallet',
})
domWindow.document.write('<!doctype html><html><body></body></html>')
Object.defineProperty(domWindow.document, 'compatMode', {
  configurable: true,
  value: 'CSS1Compat',
})
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'SVGElement',
  'Node',
  'Element',
  'Event',
  'CustomEvent',
  'MutationObserver',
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
    value: domWindow[key],
  })
}
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })
Object.defineProperty(globalThis, 'IntersectionObserver', {
  configurable: true,
  value: class {
    constructor(private callback: IntersectionObserverCallback) {}
    observe(target: Element) {
      this.callback(
        [
          {
            target,
            isIntersecting: true,
            intersectionRatio: 1,
          } as IntersectionObserverEntry,
        ],
        this as unknown as IntersectionObserver
      )
    }
    disconnect() {}
  },
})

const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const {
  createRouter,
  createRootRoute,
  createMemoryHistory,
  RouterContextProvider,
} = await import('@tanstack/react-router')
const { QueryClient, QueryClientProvider } =
  await import('@tanstack/react-query')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { Wallet } = await import('./index')
const { StoreWalletProduct } = await import('../store/wallet-product-page')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const i18n = createInstance()
await i18n.use(initReactI18next).init({ lng: 'en', resources: {} })
const { useSystemConfigStore } = await import('@/stores/system-config-store')
const originalConfig = useSystemConfigStore.getState().config
const originalGet = api.get
const originalPost = api.post
const originalAdapter = api.defaults.adapter
const mounted: Array<{
  root: ReturnType<typeof createRoot>
  container: HTMLDivElement
}> = []
async function render(node: React.ReactNode) {
  const container = document.createElement('div')
  document.body.append(container)
  const root = createRoot(container)
  mounted.push({ root, container })
  await act(async () => {
    const router = createRouter({
      routeTree: createRootRoute(),
      history: createMemoryHistory({
        initialEntries: [
          window.location.pathname +
            window.location.search +
            window.location.hash,
        ],
      }),
    })
    root.render(
      <RouterContextProvider router={router}>
        <I18nextProvider i18n={i18n}>{node}</I18nextProvider>
      </RouterContextProvider>
    )
  })
  return container
}

afterEach(async () => {
  for (const { root, container } of mounted.splice(0)) {
    await act(async () => root.unmount())
    container.remove()
  }
  api.get = originalGet
  api.post = originalPost
  api.defaults.adapter = originalAdapter
  window.sessionStorage.clear()
  useAuthStore.getState().auth.reset('complete')
  useSystemConfigStore.setState({ config: originalConfig })
  window.history.replaceState({}, '', '/wallet')
})
after(() => domWindow.close())

async function setSectionOpen(section: HTMLDetailsElement, open: boolean) {
  await act(async () => {
    section.open = open
    section.dispatchEvent(new window.Event('toggle'))
    await new Promise((resolve) => setTimeout(resolve, 15))
  })
}

async function waitForText(element: Element, expected: RegExp) {
  const deadline = Date.now() + 2000
  while (!expected.test(element.textContent ?? '') && Date.now() < deadline) {
    await act(() => new Promise<void>((resolve) => setTimeout(resolve, 10)))
  }
  assert.match(element.textContent ?? '', expected)
}

async function renderWallet(
  activated = false,
  options: {
    setting?: AuthUser['setting']
    quota?: number
    preview?: boolean
    openSections?: boolean
    publicStatus?: () => Promise<Record<string, unknown>>
    pendingSubscription?: unknown
    pendingPancakeSubscription?: unknown
    selfQuota?: number
    storeProduct?: boolean
    nativeChannels?: unknown
    resetVouchers?: unknown[] | Promise<unknown[]>
    checkinStatus?: Record<string, unknown>
    unavailableTransferReads?: boolean
    nativeResponse?: (
      url: string,
      method: string,
      data: unknown,
      config: InternalAxiosRequestConfig
    ) => unknown
    user?: Partial<AuthUser>
  } = {}
) {
  const reads: string[] = []
  const user = JSON.parse(
    JSON.stringify({
      ...options.user,
      id: 7,
      username: 'checkout-user',
      role: 1,
      developer_access_granted: activated,
      quota: options.quota ?? 0,
      setting: options.setting,
    })
  )
  const refreshedUser = { ...user, quota: options.selfQuota ?? user.quota }
  useAuthStore.getState().auth.setUser(user)
  if (user.wallet_unit === 'core_credit') {
    useAuthStore.getState().auth.setBundle({
      user,
      access_token: 'synthetic-wallet-session',
      token_type: 'Bearer',
      access_expires_at: 9999999999,
      session: {
        sid: 'native-wallet-scope',
        current: true,
        login_method: 'password',
        ip: null,
        user_agent: null,
        created_at: 1,
        last_active_at: 1,
        expires_at: 9999999999,
      },
    })
    if (options.pendingSubscription) {
      window.sessionStorage.setItem(
        'lmm-commerce:7:native-wallet-scope:subscription',
        JSON.stringify(options.pendingSubscription)
      )
    }
    if (options.pendingPancakeSubscription) {
      window.sessionStorage.setItem(
        'lmm-commerce:7:native-wallet-scope:subscription-pancake',
        JSON.stringify(options.pendingPancakeSubscription)
      )
    }
    api.defaults.adapter = async (config) => {
      const url = config.url ?? ''
      if (config.method === 'get') reads.push(url)
      const body = options.nativeResponse
        ? options.nativeResponse(
            url,
            config.method ?? 'get',
            config.data,
            config
          )
        : url.endsWith('/plans')
          ? { contract: 'core.subscriptions.v1', plans: [] }
          : url.endsWith('/purchases')
            ? { contract: 'core.subscriptions.v1', purchases: [] }
            : url.endsWith('/campaigns')
              ? { contract: 'core.promotions.v1', campaigns: [] }
              : url.endsWith('/history')
                ? { contract: 'core.promotions.v1', claims: [] }
                : (() => {
                    throw new Error(`Unexpected native request: ${url}`)
                  })()
      return { data: body, status: 200, statusText: 'OK', headers: {}, config }
    }
  }
  api.get = (async (url) => {
    reads.push(String(url))
    if (url === '/api/status') {
      return {
        data: { success: true, data: (await options.publicStatus?.()) ?? {} },
      }
    }
    if (url === '/api/checkin/capabilities') {
      return {
        data: { success: true, data: { enabled: !!options.checkinStatus } },
      }
    }
    if (url === '/api/user/checkin' && options.checkinStatus) {
      return { data: { success: true, data: options.checkinStatus } }
    }
    if (url === '/api/site/navigation') {
      return {
        data: {
          success: true,
          message: '',
          data: { value: '{}', revision: 1 },
        },
      }
    }
    if (url === '/api/subscription/self/reset-vouchers') {
      return {
        data: { success: true, data: (await options.resetVouchers) ?? [] },
      }
    }
    // Retired subscription routes and explicitly unavailable transfer reads
    // return a migration error, never a successful empty collection.
    if (
      user.wallet_unit === 'core_credit' &&
      typeof url === 'string' &&
      (url.startsWith('/api/subscription/') ||
        (options.unavailableTransferReads &&
          (url === '/api/wallet/balance' || url === '/api/wallet-transfer')))
    ) {
      throw new AxiosError(
        'Request failed with status code 503',
        undefined,
        undefined,
        undefined,
        {
          status: 503,
          statusText: 'Unavailable',
          data: { error: { code: 'core_migration_incomplete' } },
          headers: {},
          config: { url } as InternalAxiosRequestConfig,
        }
      )
    }
    return {
      data: {
        success: true,
        data:
          url === '/api/user/payments/channels'
            ? (options.nativeChannels ?? { available: false, channels: [] })
            : url === '/api/user/self'
              ? refreshedUser
              : url.startsWith('/api/user/topup/self?')
                ? {
                    items: [],
                    total: 0,
                  }
                : url === '/api/user/aff'
                  ? ''
                  : [],
      },
    }
  }) as typeof api.get
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  const container = await render(
    <QueryClientProvider client={queryClient}>
      {options.storeProduct ? (
        <StoreWalletProduct />
      ) : (
        <Wallet preview={options.preview} />
      )}
    </QueryClientProvider>
  )
  if (options.openSections !== false) {
    for (const id of ['wallet-rewards', 'available-rewards']) {
      const section = container.querySelector<HTMLDetailsElement>(`#${id}`)
      if (section) await setSectionOpen(section, true)
    }
  }
  return { container, queryClient, reads }
}

test('unavailable ledger facts disable wallet writes without inventing zero amounts or starting quotes', async () => {
  window.history.replaceState({}, '', '/wallet')
  const posts: string[] = []
  api.post = (async (url: string) => {
    posts.push(url)
    throw new Error('Unavailable wallet must not write')
  }) as typeof api.post
  const { container, queryClient } = await renderWallet(true, {
    quota: 500000,
    user: {
      financial_projection_available: false,
      aff_quota: 900000,
      aff_history_quota: 800000,
    },
  })
  assert.match(container.textContent ?? '', /Wallet data is unavailable/)
  assert.equal(container.querySelector('#topup-amount'), null)
  assert.equal(
    container.querySelector('[data-testid^="wallet-token-cloud-"]'),
    null
  )
  assert.doesNotMatch(container.textContent ?? '', /Subscriptions/)
  assert.doesNotMatch(container.textContent ?? '', /Add funds|Review payment/)
  for (const label of ['Transfer']) {
    const button = [
      ...container.querySelectorAll<HTMLButtonElement>('button'),
    ].find((item) => item.textContent?.trim() === label)
    assert.ok(button?.disabled, label)
    await act(async () => button.click())
  }
  assert.doesNotMatch(
    container.querySelector('#wallet-balance')?.textContent ?? '',
    /500,000|0\.00/
  )
  assert.equal(posts.length, 0)
  queryClient.clear()
})

test('unknown historical money retains credits and offers authoritative reward preview', async () => {
  window.history.replaceState({}, '', '/wallet')
  const posts: string[] = []
  api.post = (async (url: string) => {
    posts.push(url)
    throw new Error('No native payment capability')
  }) as typeof api.post
  const { container, queryClient, reads } = await renderWallet(true, {
    quota: 199671,
    unavailableTransferReads: true,
    user: {
      financial_projection_available: true,
      usage_projection_available: false,
      wallet_unit: 'core_credit',
      wallet_money_basis: 'unknown',
      wallet_money_available: false,
      wallet_spendable_quota: 199671,
      wallet_reserved_quota: 280,
      wallet_debt: 0,
      used_quota: undefined,
      request_count: undefined,
      aff_quota: undefined,
      aff_history_quota: undefined,
      aff_count: undefined,
    },
  })
  assert.match(
    container.querySelector('#wallet-balance')?.textContent ?? '',
    /199,671 Credits/
  )
  assert.match(
    container.querySelector('#wallet-balance')?.textContent ?? '',
    /280 Credits/
  )
  assert.equal(container.querySelector('#topup-amount'), null)
  assert.equal(
    [...container.querySelectorAll('button')].some(
      (b) => b.textContent?.trim() === 'Subscribe Now'
    ),
    false
  )
  assert.equal(container.querySelector('#native-redeem-code'), null)
  const transferButton = [...container.querySelectorAll('button')].find(
    (item) => item.textContent?.trim() === 'Transfer'
  )
  assert.ok(transferButton && !transferButton.disabled)
  await act(async () => {
    transferButton.click()
    await new Promise((resolve) => setTimeout(resolve, 30))
  })
  const createButton = [...document.querySelectorAll('button')].find(
    (item) => item.textContent?.trim() === 'Create transfer link'
  )
  assert.ok(
    createButton?.disabled,
    'the real balance endpoint must establish transfer readiness'
  )
  assert.ok(reads.includes('/api/wallet/balance'))
  assert.ok(reads.includes('/api/wallet-transfer'))
  assert.match(document.body.textContent ?? '', /Failed to load wallet balance/)
  assert.match(
    document.body.textContent ?? '',
    /Failed to load transfer history/
  )
  assert.doesNotMatch(document.body.textContent ?? '', /No transfers yet/)
  const close = [...document.querySelectorAll('button')].find(
    (item) => item.textContent?.trim() === 'Close'
  )
  assert.ok(close)
  await act(async () => close.click())
  assert.equal(
    container.querySelector('a[href="/core/v1/affiliate/claim"]'),
    null
  )
  assert.equal(container.querySelector('#transfer-amount'), null)
  assert.equal(container.querySelector('#native-payment-amount'), null)
  assert.equal(posts.length, 0)
  queryClient.clear()
})

test('native recharge stays disabled for unavailable or unreadable wallet facts even if a channel exists', async () => {
  const channels = {
    available: true,
    channels: [
      { id: '1', provider: 'stripe', environment: 'test', currency: 'USD' },
    ],
  }
  for (const [financial, quota] of [
    [false, 199671],
    [true, Number.MAX_SAFE_INTEGER + 1],
  ] as const) {
    const posts: string[] = []
    api.post = (async (url: string) => {
      posts.push(url)
      throw new Error('unavailable wallet must not initiate payment')
    }) as typeof api.post
    const { container, queryClient } = await renderWallet(true, {
      quota,
      storeProduct: true,
      nativeChannels: channels,
      user: {
        financial_projection_available: financial,
        wallet_unit: 'core_credit',
        wallet_money_basis: 'unknown',
        wallet_money_available: false,
      },
    })
    assert.equal(container.querySelector('#native-payment-amount'), null)
    assert.equal(
      container.querySelector('a[href="/store/products/wallet-topup"]'),
      null
    )
    assert.equal(posts.length, 0)
    queryClient.clear()
    for (const { root, container } of mounted.splice(0)) {
      await act(async () => root.unmount())
      container.remove()
    }
  }
})

test('wallet puts purchase beside the header actions and leaves old receipts to history and callbacks', async () => {
  const { saveNativeCheckout, readNativeCheckout } =
    await import('./lib/native-checkout')
  const owner = JSON.stringify([7, 'native-wallet-scope'])
  const channel = {
    id: '1',
    provider: 'stripe',
    environment: 'test',
    currency: 'USD',
  } as const
  const request = {
    request_key: 'synthetic-old-wallet-payment',
    channel_id: channel.id,
    amount_minor: '1000',
    currency: channel.currency,
  }
  const quote = {
    ...request,
    account_id: '7',
    order_id: 'top_42042',
    provider: channel.provider,
    environment: channel.environment,
    credit_units: '5000000',
    credit_unit: 'credit_500k_usd',
  } as const
  saveNativeCheckout(
    owner,
    { channel, request, quote, submitted: true },
    window.sessionStorage
  )

  const { container, reads, queryClient } = await renderWallet(true, {
    quota: 199671,
    user: {
      wallet_unit: 'core_credit',
      financial_projection_available: true,
      wallet_money_basis: 'unknown',
    },
  })
  assert.match(
    container.querySelector('#wallet-balance')?.textContent ?? '',
    /199,671 Credits/
  )
  assert.equal(
    container.querySelector('#native-payment-amount, #wallet-checkout'),
    null
  )
  assert.equal(reads.includes('/api/user/payments/channels'), false)
  assert.doesNotMatch(
    container.textContent ?? '',
    /Add funds|Wallet top-up|Review payment/
  )
  const balance = container.querySelector('#wallet-balance')
  const purchase = container.querySelector<HTMLAnchorElement>(
    'a[href="/store/products/wallet-topup"]'
  )
  assert.ok(purchase)
  assert.equal(purchase.textContent?.trim(), 'Purchase credits')
  const hint = document.getElementById(
    purchase.getAttribute('aria-describedby') ?? ''
  )
  assert.equal(
    hint?.textContent?.trim(),
    'Choose an amount in the shop and review it before paying.'
  )
  assert.equal(balance?.contains(purchase), false)
  assert.ok(hint?.classList.contains('sr-only'))
  const actions = purchase.parentElement
  assert.ok(actions)
  assert.match(actions.textContent ?? '', /Order History/)
  assert.equal(
    container.querySelectorAll('a[href="/store/products/wallet-topup"]').length,
    1
  )
  purchase.focus()
  assert.equal(document.activeElement, purchase)
  assert.equal(
    reads.some((path) => path.startsWith('/api/store/products')),
    false
  )
  assert.doesNotMatch(container.textContent ?? '', /top_42042/)
  assert.equal(
    reads.some((path) => path.startsWith('/api/user/payments/checkout/')),
    false
  )
  assert.equal(
    readNativeCheckout(owner, window.sessionStorage)?.quote?.order_id,
    'top_42042'
  )
  assert.match(container.textContent ?? '', /Order History/)
  assert.match(container.textContent ?? '', /Transfer/)
  queryClient.clear()
})

test('relay shop takes guests back to the selected listing and gives members both checkout actions', async () => {
  const { RelayCatalogue } = await import('../ssmcp/relay-catalogue')
  window.history.replaceState({}, '', '/ssmcp-preview')
  const reads: string[] = []
  const items = [
    { id: 'wallet-topup', record_kind: 'wallet_topup', payment_methods: [] },
    {
      id: 'relay-pack',
      title: 'Relay traffic',
      payment_methods: ['balance'],
      price_quota: 500000,
    },
  ]
  api.get = (async (url: string) => {
    reads.push(url)
    return { data: { success: true, data: { items, has_more: false } } }
  }) as typeof api.get
  const client = new QueryClient()
  const container = await render(
    <QueryClientProvider client={client}>
      <RelayCatalogue embedded />
    </QueryClientProvider>
  )
  const actions = () =>
    Array.from(container.querySelectorAll('article a')).map((link) =>
      link.getAttribute('href')
    )
  await waitForText(container, /Sign in to buy/)
  const targets = ['/store/products/wallet-topup', '/store/products/relay-pack']
  assert.deepEqual(
    actions(),
    targets.map((target) => `/sign-in?redirect=${encodeURIComponent(target)}`)
  )
  await act(async () => {
    useAuthStore.getState().auth.setUser({ id: 7, status: 1 } as AuthUser)
  })
  await waitForText(container, /Buy now/)
  assert.deepEqual(actions(), targets)
  assert.match(container.textContent ?? '', /Choose amount/)
  assert.match(container.textContent ?? '', /Pay with balance/)
  assert.ok(reads.includes('/api/ssmcp/store/products'))
  assert.ok(!reads.includes('/api/store/products'))
  client.clear()
})

test('relay keeps a submitted receipt accessible after top-up is delisted', async () => {
  const { createRoute, RouterProvider } = await import('@tanstack/react-router')
  const { RelayStoreProduct } = await import('../ssmcp/store')
  const { saveNativeCheckout } = await import('./lib/native-checkout')
  const path = '/store/products/wallet-topup'
  window.history.replaceState({}, '', path)
  useAuthStore.getState().auth.setUser({ id: 7, status: 1 } as AuthUser)
  const channel = {
    id: '1',
    provider: 'stripe',
    environment: 'test',
    currency: 'USD',
  } as const
  const request = {
    request_key: 'synthetic-payment',
    channel_id: channel.id,
    amount_minor: '1000',
    currency: channel.currency,
  }
  const quote = {
    ...request,
    account_id: '7',
    order_id: 'top_42',
    provider: channel.provider,
    environment: channel.environment,
    credit_units: '5000000',
    credit_unit: 'credit_500k_usd',
  } as const
  saveNativeCheckout(
    JSON.stringify([7, null]),
    { channel, request, quote, submitted: true },
    window.sessionStorage
  )
  const reads: string[] = []
  const writes: string[] = []
  api.post = (async (url: string) => {
    writes.push(url)
    throw new Error('Receipt lookup must not issue a payment')
  }) as typeof api.post
  api.get = (async (url: string) => {
    reads.push(url)
    if (url.endsWith('/products/wallet-topup')) {
      return { data: { success: false, code: 'STORE_NOT_FOUND' } }
    }
    if (url === '/api/user/payments/checkout/top_42') {
      return {
        data: {
          success: true,
          data: {
            ...quote,
            state: 'credit_pending',
            provider_paid: true,
            core_credit_confirmed: false,
          },
        },
      }
    }
    const data =
      url === '/api/site/navigation' ? { value: '', revision: 1 } : {}
    return { data: { success: true, message: '', data } }
  }) as typeof api.get
  const root = createRootRoute()
  const product = createRoute({
    getParentRoute: () => root,
    path: '/store/products/$productId',
    component: RelayStoreProduct,
  })
  const router = createRouter({
    routeTree: root.addChildren([product]),
    history: createMemoryHistory({ initialEntries: [path] }),
  })
  const client = new QueryClient()
  await router.load()
  const container = await render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  )
  await waitForText(container, /top_42/)
  const refresh = Array.from(container.querySelectorAll('button')).find(
    (button) => button.textContent?.trim() === 'Refresh payment status'
  )
  assert.ok(refresh)
  await act(async () => refresh.click())
  await waitForText(container, /Waiting for wallet credit/)
  assert.ok(reads.some((url) => url.endsWith('/products/wallet-topup')))
  assert.ok(reads.includes('/api/user/payments/checkout/top_42'))
  assert.ok(!reads.includes('/api/user/payments/channels'))
  assert.equal(container.querySelector('#native-payment-amount'), null)
  assert.deepEqual(writes, [])
  client.clear()
})

test('unknown historical money still requires explicitly confirmed quoted native recharge', async () => {
  window.history.replaceState({}, '', '/store/products/wallet-topup')
  window.sessionStorage.clear()
  const posts: Array<{ url: string; data: Record<string, string> }> = []
  api.post = (async (url: string, data: Record<string, string>) => {
    posts.push({ url, data: { ...data } })
    if (url.endsWith('/quote')) {
      return {
        data: {
          success: true,
          data: {
            ...data,
            order_id: 'top_42',
            account_id: '7',
            provider: 'stripe',
            environment: 'test',
            credit_units: '5000000',
            credit_unit: 'credit_500k_usd',
          },
        },
      }
    }
    throw new Error('synthetic confirmation deliberately stops before payment')
  }) as typeof api.post
  const { container, queryClient } = await renderWallet(true, {
    quota: 199671,
    storeProduct: true,
    user: {
      financial_projection_available: true,
      usage_projection_available: false,
      wallet_unit: 'core_credit',
      wallet_money_basis: 'unknown',
      wallet_money_available: false,
      wallet_spendable_quota: 199671,
      wallet_reserved_quota: 280,
      wallet_debt: 0,
    },
    nativeChannels: {
      available: true,
      channels: [
        {
          id: '9',
          provider: 'epay',
          payment_type: ' Balance ',
          environment: 'test',
          currency: 'USD',
        },
        { id: '1', provider: 'stripe', environment: 'test', currency: 'USD' },
      ],
    },
  })
  const button = (label: string) => {
    const value = [
      ...container.querySelectorAll<HTMLButtonElement>('button'),
    ].find((item) => item.textContent?.trim() === label)
    assert.ok(value, label)
    return value
  }
  assert.match(container.textContent ?? '', /199,671 Credits/)
  assert.match(container.textContent ?? '', /Wallet top-up/)
  assert.match(
    container.textContent ?? '',
    /cannot pay with your wallet balance/
  )
  const select = container.querySelector<HTMLSelectElement>(
    '#native-payment-channel'
  )
  assert.ok(select)
  assert.deepEqual(
    [...select.options].map((option) => option.value),
    ['1']
  )
  assert.equal(posts.length, 0)
  await act(async () => {
    button('Review payment').click()
    await new Promise((r) => setTimeout(r, 20))
  })
  assert.equal(posts.length, 1)
  assert.equal(posts[0].url, '/api/user/payments/quote')
  assert.equal(posts[0].data.channel_id, '1')
  assert.match(container.textContent ?? '', /5,000,000 Credits/)
  assert.match(container.textContent ?? '', /USD 10\.00/)
  await act(async () => {
    button('Confirm payment').click()
    await new Promise((r) => setTimeout(r, 20))
  })
  assert.equal(posts.length, 2)
  assert.equal(posts[1].url, '/api/user/payments/checkout')
  assert.equal(posts[1].data.request_key, posts[0].data.request_key)
  assert.equal(posts[1].data.expected_credit_units, '5000000')
  assert.equal(posts[1].data.amount_minor, '1000')
  assert.equal(posts[1].data.currency, 'USD')
  queryClient.clear()
})

test('native wallet uses declared current rates without legacy display flags and keeps the exact credit balance', async () => {
  const { container, queryClient, reads } = await renderWallet(true, {
    publicStatus: async () => ({
      currency_unit: 'credit',
      credit_unit_schema_version: 2,
      credits_per_usd: 500000,
      credits_per_usd_exact: '500000',
      ledger_quota_per_usd: 500000,
      ledger_quota_per_usd_exact: '500000',
      quota_unit: 'LEDGER_QUOTA',
      cny_per_usd: '6.700304',
    }),
    quota: 8065639,
    setting: JSON.stringify({ wallet_display_currency: 'CNY' }),
    openSections: false,
    user: {
      financial_projection_available: true,
      usage_projection_available: true,
      normalized_used_quota: 1250000,
      used_quota: 2000000,
      request_count: 37,
      wallet_unit: 'core_credit',
      wallet_money_basis: 'unknown',
      wallet_money_available: false,
    },
  })
  const balance = container.querySelector('#wallet-balance')
  assert.match(balance?.textContent ?? '', /Reference value/)
  assert.ok(balance)
  await waitForText(balance, /≈ 108\.08 CNY/)
  assert.match(balance?.textContent ?? '', /8,065,639 Credits/)
  assert.equal(
    balance?.querySelector<HTMLDetailsElement>('[data-native-wallet-details]')
      ?.open,
    false
  )
  const account = useAuthStore.getState().auth.user
  assert.ok(account)
  for (const [currency, reference] of [
    ['CNY', '≈ 108.08 CNY'],
    ['USD', '≈ 16.13 USD'],
    ['CREDIT', null],
  ] as const) {
    await act(async () => {
      useAuthStore.getState().auth.setUser({
        ...account,
        setting: JSON.stringify({ wallet_display_currency: currency }),
      })
    })
    const text: string = balance?.textContent ?? ''
    assert.match(text, /8,065,639 Credits/)
    assert.match(text, /Total Usage1,250,000 Credits/)
    assert.match(text, /API Requests37/)
    if (reference) {
      assert.ok(text.includes(reference))
    } else {
      assert.match(text, /Current Balance/)
      assert.doesNotMatch(text, /≈|Reference value unavailable/)
    }
  }
  assert.equal(useAuthStore.getState().auth.user?.quota, 8065639)
  assert.equal(useAuthStore.getState().auth.user?.wallet_money_available, false)
  assert.equal(useAuthStore.getState().auth.user?.wallet_money_basis, 'unknown')
  assert.ok(
    !reads.some(
      (url) =>
        url.startsWith('/core/v1/subscriptions/') ||
        url.startsWith('/core/v1/promotions/')
    )
  )
  assert.equal(container.querySelector('#subscription-plans'), null)
  const rewards = container.querySelector<HTMLDetailsElement>('#wallet-rewards')
  assert.ok(rewards)
  await setSectionOpen(rewards, true)
  assert.ok(reads.includes('/core/v1/promotions/campaigns'))
  assert.ok(
    !reads.some(
      (url) =>
        url.includes('/subscriptions') || url.startsWith('/api/subscription')
    )
  )
  queryClient.clear()
})

test('Wallet disclosure offers daily check-in when the campaign list is empty', async () => {
  const { container, queryClient, reads } = await renderWallet(true, {
    openSections: false,
    user: {
      wallet_unit: 'core_credit',
      financial_projection_available: true,
      wallet_spendable_quota: 0,
    },
    checkinStatus: {
      enabled: true,
      today: '2026-12-06',
      month: '2026-12',
      calendar_offset_seconds: 0,
      policy_revision: 1,
      checked_in_today: false,
      reward_range: null,
      today_record: null,
      records: [],
      total_checkins: 0,
      total_quota_awarded: '0',
    },
  })
  assert.ok(!reads.includes('/api/checkin/capabilities'))
  const section = container.querySelector<HTMLDetailsElement>('#wallet-rewards')
  assert.ok(section)
  await setSectionOpen(section, true)
  await waitForText(section, /Check in now/)
  assert.ok(reads.includes('/api/checkin/capabilities'))
  assert.ok(reads.includes('/api/user/checkin'))
  assert.ok(reads.includes('/core/v1/promotions/campaigns'))
  const action = [...section.querySelectorAll('button')].find(
    (button) => button.textContent?.trim() === 'Check in now'
  )
  assert.ok(action && !action.disabled)
  assert.doesNotMatch(section.textContent ?? '', /Reward history/)
  queryClient.clear()
})

test('Wallet layout preview preserves the signed-in account and mounts no financial clients', async () => {
  const requests: string[] = []
  const { container } = await renderWallet(true, {
    preview: true,
    user: { wallet_unit: 'core_credit', financial_projection_available: true },
    nativeResponse: (url) => {
      requests.push(url)
      throw new Error('Preview must not request financial data')
    },
  })
  assert.match(container.textContent ?? '', /Wallet data is unavailable/)
  assert.equal(container.querySelector('#wallet-checkout'), null)
  assert.equal(
    container.querySelector('a[href="/store/products/wallet-topup"]'),
    null
  )
  assert.equal(requests.length, 0)
  assert.equal(useAuthStore.getState().auth.user?.id, 7)
  for (const button of container.querySelectorAll('button')) {
    assert.equal(button.disabled, true, button.textContent ?? '')
  }
})

test('personal billing dialog shows a retryable error instead of an empty history for root', async () => {
  const { BillingHistoryDialog } =
    await import('./components/dialogs/billing-history-dialog')
  useAuthStore
    .getState()
    .auth.setUser({ id: 7, username: 'root-fixture', role: 100 } as AuthUser)
  const urls: string[] = []
  let failed = true
  api.get = (async (url: string) => {
    urls.push(url)
    if (failed) throw new Error('503 core_migration_incomplete')
    return { data: { success: true, data: { items: [], total: 0 } } }
  }) as typeof api.get
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  await render(
    <QueryClientProvider client={queryClient}>
      <BillingHistoryDialog open onOpenChange={() => {}} />
    </QueryClientProvider>
  )
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 30))
  })
  const dialog = document.querySelector('[role="dialog"]')
  assert.ok(dialog)
  assert.match(dialog.textContent ?? '', /Failed to load billing history/)
  assert.doesNotMatch(dialog.textContent ?? '', /No billing records found/)
  assert.doesNotMatch(dialog.textContent ?? '', /Complete Order/)
  const retry = [...dialog.querySelectorAll('button')].find(
    (button) => button.textContent?.trim() === 'Retry'
  )
  assert.ok(retry)
  failed = false
  await act(async () => {
    retry.click()
    await new Promise((resolve) => setTimeout(resolve, 30))
  })
  assert.match(dialog.textContent ?? '', /No billing records found/)
  assert.doesNotMatch(
    dialog.textContent ?? '',
    /Failed to load billing history/
  )
  assert.ok(urls.every((url) => url.startsWith('/api/user/topup/self?')))
  queryClient.clear()
})
