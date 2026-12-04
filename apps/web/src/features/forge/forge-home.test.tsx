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
import { after, afterEach, describe, test } from 'node:test'

import { Window } from 'happy-dom'

import type { AuthUser } from '@/stores/auth-store'

const domWindow = new Window({ url: 'https://console.example.test/' })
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
  'HTMLAnchorElement',
  'HTMLButtonElement',
  'HTMLFormElement',
  'HTMLInputElement',
  'SVGElement',
  'Node',
  'Element',
  'Event',
  'MouseEvent',
  'PointerEvent',
  'FocusEvent',
  'CustomEvent',
  'MutationObserver',
  'IntersectionObserver',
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

// Keep unrelated React integration tests on the OS reduced-motion path;
// the motion lifecycle has its own manually stepped animation tests.
const matchMediaStub = (media: string) => ({
  matches: media === '(prefers-reduced-motion: reduce)',
  media,
  addListener() {},
  removeListener() {},
  addEventListener() {},
  removeEventListener() {},
  dispatchEvent() {
    return false
  },
})
Object.defineProperty(domWindow, 'matchMedia', {
  configurable: true,
  value: matchMediaStub,
})
Object.defineProperty(globalThis, 'matchMedia', {
  configurable: true,
  value: matchMediaStub,
})
Object.defineProperty(globalThis, 'customElements', {
  configurable: true,
  value: {
    get() {
      return undefined
    },
    define() {},
  },
})

const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { QueryClient, QueryClientProvider } =
  await import('@tanstack/react-query')
const {
  Outlet,
  RouterProvider,
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
} = await import('@tanstack/react-router')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const { Footer } = await import('@/components/layout/components/footer')
const { ForgeHome } = await import('./forge-home')

const originalGet = api.get
const reactTestGlobals = globalThis as typeof globalThis & {
  IS_REACT_ACT_ENVIRONMENT?: boolean
}
reactTestGlobals.IS_REACT_ACT_ENVIRONMENT = true

const i18n = createInstance()
await i18n.use(initReactI18next).init({
  lng: 'en',
  resources: { en: { translation: {} } },
})

async function flushEffects() {
  await new Promise((resolve) => setTimeout(resolve, 20))
}

function makeRouter(component = ForgeHome, includeSharedFooter = false) {
  const rootRoute = createRootRoute({
    component: () => (
      <>
        <Outlet />
        {includeSharedFooter && <Footer />}
      </>
    ),
  })
  const homeRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: '/',
    component,
  })
  const routes = [
    '/challenges',
    '/dashboard',
    '/developers',
    '/open-source-bounties',
    '/pricing',
    '/security',
    '/sign-in',
    '/sign-up',
    '/wallet',
  ].map((path) =>
    createRoute({
      getParentRoute: () => rootRoute,
      path,
      component: () => null,
    })
  )
  const challengeDetailRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: '/challenges/$challengeId',
    component: () => null,
  })

  return createRouter({
    routeTree: rootRoute.addChildren([
      homeRoute,
      ...routes,
      challengeDetailRoute,
    ]),
    history: createMemoryHistory({ initialEntries: ['/'] }),
  })
}

async function renderHome(
  user: AuthUser | null,
  assistantEnabled = true,
  statusPending = false,
  options: {
    registrationEnabled?: boolean
    accountAssistantStatus?: () => Promise<{
      enabled: boolean
      route_available?: boolean
    }>
    component?: typeof ForgeHome
    headerNavModules?: string
    serverAddress?: string
    footerHtml?: string
    includeSharedFooter?: boolean
  } = {}
) {
  useAuthStore.getState().auth.setUser(user)
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: {
        refetchOnReconnect: false,
        refetchOnWindowFocus: false,
        retry: false,
      },
    },
  })
  const router = makeRouter(options.component, options.includeSharedFooter)
  const container = document.createElement('div')
  document.body.append(container)
  const root = createRoot(container)

  api.get = (async (url) => {
    if (url === '/api/site/navigation') {
      return {
        data: {
          success: true,
          message: '',
          data: { value: options.headerNavModules ?? '{}', revision: 1 },
        },
      }
    }
    if (url === '/api/notice') {
      return { data: { success: true, data: '' } }
    }
    if (url === '/api/status') {
      if (statusPending) return await new Promise(() => undefined)
      return {
        data: {
          success: true,
          data: {
            backend_capabilities: { bounty_public_read: false },
            assistant: { enabled: assistantEnabled },
            register_enabled: options.registrationEnabled ?? true,
            HeaderNavModules: options.headerNavModules,
            server_address: options.serverAddress,
            footer_html: options.footerHtml,
            data: { server_address: 'https://nested.example.test' },
          },
        },
      }
    }
    if (url === '/api/assistant/status') {
      const data = options.accountAssistantStatus
        ? await options.accountAssistantStatus()
        : { enabled: true, route_available: true }
      return { data: { success: true, data } }
    }
    if (url === '/api/assistant/pre-conversation-presets') {
      return {
        data: {
          success: true,
          data: {
            generation: 1_786_500_000,
            version: 'generated-v1',
            presets: [
              {
                id: 'generated_model_setup',
                label: 'Model setup',
                prompt: 'Configure a current model for my coding client.',
              },
              {
                id: 'generated_cost_review',
                label: 'Estimate cost',
                prompt: 'Estimate the cost of my expected model usage.',
              },
            ],
          },
        },
      }
    }
    return { data: { success: true, data: [] } }
  }) as typeof api.get

  await act(async () => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <RouterProvider router={router} />
        </I18nextProvider>
      </QueryClientProvider>
    )
    await flushEffects()
  })
  await act(flushEffects)

  return { container, queryClient, root, router }
}

async function selectApiExamples(container: HTMLElement) {
  const toggle = Array.from(container.querySelectorAll('button')).find(
    (button) => button.textContent === 'Other clients / API key'
  )
  assert.ok(toggle)
  await act(async () => {
    toggle.click()
    await flushEffects()
  })
}

async function unmountHome(rendered: Awaited<ReturnType<typeof renderHome>>) {
  await act(async () => rendered.root.unmount())
  rendered.queryClient.clear()
  rendered.container.remove()
}

afterEach(() => {
  api.get = originalGet
  useAuthStore.getState().auth.reset('complete')
  window.localStorage.clear()
  window.sessionStorage.clear()
  document.body.replaceChildren()
})

after(() => domWindow.close())

test('publishes the configured site footer through the inline HTML renderer', async () => {
  const rendered = await renderHome(null, false, false, {
    footerHtml: '<strong>Operator footer</strong>',
    includeSharedFooter: true,
  })
  try {
    const footer = rendered.container.querySelector(
      '.lmm-home-footer .custom-footer'
    )
    assert.equal(footer?.textContent, 'Operator footer')
    assert.equal(rendered.container.querySelector('.lmm-home-footer img'), null)
    assert.equal(
      rendered.container.querySelectorAll('footer .lmm-brand-icon').length,
      1
    )
  } finally {
    await unmountHome(rendered)
  }
})

describe('ForgeHome code preview accessibility', () => {
  test('switches complete request examples with arrow keys and exposes the active panel', async () => {
    const rendered = await renderHome(null)
    await act(async () => {
      const selector = Array.from(
        rendered.container.querySelectorAll('button')
      ).find((button) => button.textContent === 'Other clients / API key')
      assert.ok(selector)
      selector.click()
    })
    const tabs = Array.from(
      rendered.container.querySelectorAll<HTMLButtonElement>('[role="tab"]')
    )
    assert.equal(tabs.length, 4)
    assert.equal(tabs.filter((tab) => tab.tabIndex === 0).length, 1)
    await act(async () => {
      tabs[0].focus()
      tabs[0].dispatchEvent(
        new window.KeyboardEvent('keydown', {
          key: 'ArrowRight',
          bubbles: true,
        })
      )
      await flushEffects()
    })
    assert.equal(tabs[1].getAttribute('aria-selected'), 'true')
    assert.equal(document.activeElement, tabs[1])
    const panel = rendered.container.querySelector('[role="tabpanel"]')
    assert.equal(panel?.getAttribute('aria-labelledby'), tabs[1].id)
    assert.ok(panel?.textContent?.includes('process.env.LMM_API_KEY'))
    await unmountHome(rendered)
  })
})

describe('ForgeHome configured destinations', () => {
  test('closed navigation stays closed across the shell and duplicate homepage entries', async () => {
    const rendered = await renderHome(null, false, false, {
      headerNavModules: JSON.stringify({
        home: false,
        console: false,
        directory: false,
        developers: false,
        scripts: false,
        webmcp: false,
        signal: false,
        challenges: false,
        pricing: false,
        rankings: false,
        security: false,
        docs: false,
      }),
    })
    try {
      assert.equal(
        rendered.container.querySelectorAll(
          '.forge-public-nav-link, .forge-public-nav-link-active'
        ).length,
        0
      )
      assert.equal(
        rendered.container.querySelectorAll('.home-directory-link').length,
        0
      )
      for (const path of [
        '/ai-directory',
        '/pricing',
        '/developers',
        '/scripts',
        '/challenges',
        '/security',
      ]) {
        assert.equal(
          rendered.container.querySelectorAll(
            `a[href="${path}"], a[href^="${path}#"]`
          ).length,
          0,
          path
        )
      }
      assert.equal(
        rendered.container.querySelectorAll(
          '.lmm-resource-body .public-scripts-panel'
        ).length,
        0
      )
      assert.ok(
        rendered.container.querySelector('a[href="/ssmcp"]'),
        'independent tool market stays available'
      )
    } finally {
      await unmountHome(rendered)
    }
  })

  test('hides the security destination when disabled and sends gated visitors to login', async () => {
    const hidden = await renderHome(null, true, false, {
      headerNavModules: JSON.stringify({
        security: { enabled: false, requireAuth: false },
      }),
    })
    assert.equal(
      hidden.container.querySelector('.lmm-destinations a[href="/security"]'),
      null
    )
    const marketLink = hidden.container.querySelector(
      '.lmm-destinations a[href="/ssmcp"]'
    )
    assert.ok(marketLink)
    assert.match(
      marketLink.textContent ?? '',
      /Use community tools, or publish your own\./
    )
    assert.equal(marketLink.hasAttribute('aria-current'), false)
    await unmountHome(hidden)
    const gated = await renderHome(null, true, false, {
      headerNavModules: JSON.stringify({
        security: { enabled: true, requireAuth: true },
      }),
    })
    assert.ok(
      gated.container.querySelector(
        '.lmm-destinations a[href="/sign-in?redirect=%2Fsecurity"]'
      )
    )
    await unmountHome(gated)
  })
})

describe('ForgeHome API examples', () => {
  test('shows and copies the exact configured endpoint for every example', async () => {
    const rendered = await renderHome(null, false, false, {
      serverAddress: 'https://tenant.example.test:8443/gateway/v1/',
    })
    const previousClipboard = Object.getOwnPropertyDescriptor(
      navigator,
      'clipboard'
    )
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
      await selectApiExamples(rendered.container)
      assert.equal(
        rendered.container.querySelector('.lmm-endpoint-panel > code')
          ?.textContent,
        'https://tenant.example.test:8443/gateway/v1'
      )
      for (const tab of rendered.container.querySelectorAll<HTMLButtonElement>(
        '[role="tab"]'
      )) {
        await act(async () => {
          tab.click()
          await flushEffects()
        })
        const text = rendered.container.querySelector(
          '.forge-home-code-block code'
        )?.textContent
        assert.ok(text)
        assert.ok(text.includes('https://tenant.example.test:8443/gateway/'))
        assert.equal(text.includes('api.lmm.best'), false)
        const button = rendered.container.querySelector<HTMLButtonElement>(
          '.forge-home-code-card button[aria-label="Copy"]'
        )
        assert.ok(button)
        await act(async () => {
          button.click()
          await flushEffects()
        })
        assert.equal(copied.at(-1), text)
      }
      assert.equal(copied.length, 4)
    } finally {
      if (previousClipboard) {
        Object.defineProperty(navigator, 'clipboard', previousClipboard)
      } else {
        Reflect.deleteProperty(navigator, 'clipboard')
      }
      await unmountHome(rendered)
    }
  })

  test('an invalid configured endpoint cannot produce a copyable request to a fallback service', async () => {
    const rendered = await renderHome(null, false, false, {
      serverAddress: 'https://key:secret@tenant.example.test',
    })
    try {
      await selectApiExamples(rendered.container)
      const button = rendered.container.querySelector<HTMLButtonElement>(
        '.forge-home-code-card button[aria-label="Copy"]'
      )
      assert.ok(button)
      assert.equal(button.disabled, true)
      assert.equal(
        rendered.container.querySelector('.forge-home-code-block code')
          ?.textContent,
        'API address unavailable'
      )
    } finally {
      await unmountHome(rendered)
    }
  })

  test('provides complete Claude and Gemini request bodies with JSON headers', async () => {
    const rendered = await renderHome(null)
    await act(async () => {
      const selector = Array.from(
        rendered.container.querySelectorAll('button')
      ).find((button) => button.textContent === 'Other clients / API key')
      assert.ok(selector)
      selector.click()
    })
    for (const tabName of ['Claude', 'Gemini']) {
      const tab = Array.from(
        rendered.container.querySelectorAll<HTMLButtonElement>('[role="tab"]')
      ).find((button) => button.textContent === tabName)
      assert.ok(tab)
      await act(async () => {
        tab.click()
        await flushEffects()
      })
      const code =
        rendered.container.querySelector('.forge-home-code-block')
          ?.textContent ?? ''
      assert.match(code, /Content-Type: application\/json/)
      assert.match(code, /\$LMM_API_KEY/)
      const body = code.match(/-d '([\s\S]+)'$/)?.[1]
      assert.ok(body)
      const request = JSON.parse(body)
      if (tabName === 'Claude') {
        assert.match(code, /\/v1\/messages/)
        assert.ok(request.max_tokens > 0)
        assert.deepEqual(request.messages, [{ role: 'user', content: 'Hello' }])
      } else {
        assert.match(code, /\/v1beta\/models\/model-name:generateContent/)
        assert.deepEqual(request.contents, [
          { role: 'user', parts: [{ text: 'Hello' }] },
        ])
      }
    }
    await unmountHome(rendered)
  })
})

describe('Primary next step follows account access', () => {
  test('leads with the tool market and retains the account-aware action', async () => {
    const rendered = await renderHome(null)
    assert.equal(rendered.container.querySelector('#lmm-mesh-title'), null)
    assert.equal(rendered.container.querySelector('#lmm-assistant-title'), null)
    assert.ok(rendered.container.querySelector('#lmm-connect-title'))
    const actions = rendered.container.querySelectorAll('.lmm-intro-actions a')
    assert.equal(actions[0]?.getAttribute('href'), '/ssmcp')
    assert.ok(actions[0]?.textContent?.includes('Open ssmcpd'))
    assert.equal(
      actions[1]?.getAttribute('href'),
      '/sign-in?redirect=%2Fdashboard'
    )
    await unmountHome(rendered)
  })

  test('starts guests at sign-in without sending them to payment', async () => {
    const pending = await renderHome(null, true, true)
    assert.equal(
      pending.container
        .querySelector('[data-account-action]')
        ?.getAttribute('href'),
      '/sign-in?redirect=%2Fdashboard'
    )
    await unmountHome(pending)

    const ready = await renderHome(null)
    assert.equal(
      ready.container
        .querySelector('[data-account-action]')
        ?.getAttribute('href'),
      '/sign-in?redirect=%2Fdashboard'
    )
    assert.ok(
      ready.container.textContent?.includes(
        'Pay for requests with your account balance.'
      )
    )
    await unmountHome(ready)
  })

  test('does not advertise disabled registration', async () => {
    const rendered = await renderHome(null, true, false, {
      registrationEnabled: false,
    })
    assert.equal(
      rendered.container
        .querySelector('[data-account-action]')
        ?.textContent?.trim(),
      'Sign in'
    )
    await unmountHome(rendered)
  })

  test('takes a signed-in customer to client setup', async () => {
    const rendered = await renderHome(
      JSON.parse(
        JSON.stringify({
          id: 11,
          username: 'approved',
          role: 1,
          developer_access_granted: true,
        })
      )
    )
    const purchase = rendered.container.querySelector<HTMLAnchorElement>(
      '[data-account-action]'
    )
    assert.ok(purchase)
    await act(async () => {
      purchase.click()
      await flushEffects()
    })
    assert.equal(rendered.router.state.location.pathname, '/developers')
    await unmountHome(rendered)
  })

  test('takes every ordinary customer directly to client setup', async () => {
    const rendered = await renderHome(
      JSON.parse(
        JSON.stringify({
          id: 12,
          username: 'pending',
          role: 1,
          developer_access_granted: false,
        })
      )
    )
    const purchase = rendered.container.querySelector<HTMLAnchorElement>(
      '[data-account-action]'
    )
    assert.ok(purchase)
    assert.equal(purchase.textContent?.trim(), 'Continue setup')
    await act(async () => {
      purchase.click()
      await flushEffects()
    })
    assert.equal(rendered.router.state.location.pathname, '/developers')
    await unmountHome(rendered)
  })
})
