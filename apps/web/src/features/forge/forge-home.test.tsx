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

let reducedMotion = false
const matchMediaStub = (media: string) => ({
  matches: media === '(prefers-reduced-motion: reduce)' && reducedMotion,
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
const { SsmcpPage } = await import('@/features/ssmcp')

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

function makeRouter(includeSharedFooter = false) {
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
    component: ForgeHome,
  })
  const routes = [
    '/dashboard',
    '/developers',
    '/pricing',
    '/profile',
    '/security',
    '/sign-in',
    '/sign-up',
    '/ssmcp',
    '/store',
    '/wallet',
  ].map((path) =>
    createRoute({
      getParentRoute: () => rootRoute,
      path,
      component: path === '/ssmcp' ? SsmcpPage : () => null,
    })
  )

  return createRouter({
    routeTree: rootRoute.addChildren([homeRoute, ...routes]),
    history: createMemoryHistory({ initialEntries: ['/'] }),
  })
}

async function renderHome(
  user: AuthUser | null,
  options: {
    registrationEnabled?: boolean
    statusPending?: boolean
    headerNavModules?: string
    footerHtml?: string
    systemName?: string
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
  // Keep repository statistics local in these browserless tests.
  queryClient.setQueryData(['github-stars', 'TokenNotIncluded/lmm-api'], 42)
  const router = makeRouter(options.includeSharedFooter)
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
      if (options.statusPending) return await new Promise(() => undefined)
      return {
        data: {
          success: true,
          data: {
            backend_capabilities: { bounty_public_read: false },
            register_enabled: options.registrationEnabled ?? true,
            HeaderNavModules: options.headerNavModules,
            system_name: options.systemName,
            footer_html: options.footerHtml,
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

async function unmountHome(rendered: Awaited<ReturnType<typeof renderHome>>) {
  await act(async () => rendered.root.unmount())
  rendered.queryClient.clear()
  rendered.container.remove()
}

afterEach(() => {
  reducedMotion = false
  api.get = originalGet
  useAuthStore.getState().auth.reset('complete')
  window.localStorage.clear()
  window.sessionStorage.clear()
  document.body.replaceChildren()
})

after(() => domWindow.close())

test('preserves the configured site identity', async () => {
  const rendered = await renderHome(null, { systemName: 'Community API' })
  try {
    assert.equal(document.title, 'Community API')
    assert.equal(
      rendered.container.querySelector('#lmm-home-title')?.textContent,
      'Community API'
    )
  } finally {
    await unmountHome(rendered)
  }
})

for (const reduced of [false, true]) {
  test(`the global homepage renders a single tide canvas with reduced motion ${reduced}`, async () => {
    reducedMotion = reduced
    const rendered = await renderHome(null)
    try {
      const home = rendered.container.querySelector('main.lmm-home')
      assert.ok(home)
      assert.equal(rendered.container.querySelectorAll('canvas').length, 1)
      assert.ok(home.querySelector('canvas[data-tide]'))
      assert.ok(rendered.container.querySelector('header [data-tide-toggle]'))
      assert.equal(home.querySelector('[data-tide-toggle]'), null)
      assert.equal(
        home.querySelector(
          '[data-cinema-panel], [data-cinema-jump], [data-film], .lmm-orbit-mark'
        ),
        null
      )
      assert.equal(home.querySelector('a'), null)
      assert.equal(home.querySelectorAll('[data-motion-toggle]').length, 1)
      assert.equal(
        rendered.container.querySelectorAll('[data-account-action]').length,
        1
      )
      assert.ok(
        rendered.container.querySelector('header a[data-account-action]')
      )
    } finally {
      await unmountHome(rendered)
    }
  })
}

for (const language of ['zh-CN', 'zh-TW']) {
  test(`Chinese locale ${language} keeps the global homepage edition`, async () => {
    await i18n.changeLanguage(language)
    const rendered = await renderHome(null)
    try {
      assert.equal(
        rendered.container.querySelector('#lmm-home-title')?.textContent,
        'LMM API'
      )
      assert.equal(rendered.container.querySelector('#lmm-connect-title'), null)
    } finally {
      await unmountHome(rendered)
      await i18n.changeLanguage('en')
    }
  })
}

describe('ForgeHome configured destinations', () => {
  test('respects disabled public navigation in the homepage header', async () => {
    const rendered = await renderHome(null, {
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
      assert.equal(rendered.container.querySelector('.lmm-endpoints'), null)
      for (const path of [
        '/ssmcp',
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
        rendered.container.querySelector('.lmm-home a[href="/ssmcp"]'),
        null
      )
    } finally {
      await unmountHome(rendered)
    }
  })

  test('opens the SSMCP page from the primary desktop and mobile public navigation', async () => {
    domWindow.happyDOM.setWindowSize({ width: 390 })
    const rendered = await renderHome(null)
    const originalFetch = globalThis.fetch
    globalThis.fetch = (async (input: RequestInfo | URL) => {
      assert.equal(input, '/.well-known/oauth-protected-resource/mcp')
      return new Response(null, { status: 404 })
    }) as typeof fetch
    try {
      const desktop = rendered.container.querySelectorAll(
        'header .forge-primary-links a[href="/ssmcp"]'
      )
      assert.equal(desktop.length, 1)
      assert.equal(desktop[0].textContent, 'SSMCP')

      const toggle = rendered.container.querySelector<HTMLButtonElement>(
        'button[aria-controls="public-mobile-navigation"]'
      )
      assert.ok(toggle)
      await act(async () => toggle.click())
      const menu = rendered.container.querySelector('#public-mobile-navigation')
      assert.equal(menu?.getAttribute('aria-hidden'), 'false')
      assert.equal(menu?.querySelectorAll('nav a[href="/ssmcp"]').length, 1)
      const relay = menu?.querySelector<HTMLAnchorElement>(
        'nav a[href="/ssmcp"]'
      )
      assert.ok(relay)
      assert.equal(menu?.querySelector('nav a'), relay)
      assert.equal(relay.textContent, 'SSMCP')
      await act(async () => relay.click())
      assert.equal(rendered.router.state.location.pathname, '/ssmcp')
      assert.equal(rendered.container.querySelector('h1')?.textContent, 'SSMCP')
      assert.equal(rendered.container.textContent?.includes('ssmcpd'), false)
      const installer = rendered.container.querySelector<HTMLTextAreaElement>(
        '[role="tabpanel"]:not([hidden]) textarea[readonly]'
      )
      assert.ok(installer)
      assert.equal(
        installer.value,
        "curl -q --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL https://github.com/LIghtJUNction/ssmcp/releases/latest/download/install.sh | sh"
      )
    } finally {
      globalThis.fetch = originalFetch
      await unmountHome(rendered)
      domWindow.happyDOM.setWindowSize({ width: 1024 })
    }
  })

  test('keeps pricing and developer links in navigation, outside the artwork', async () => {
    const rendered = await renderHome(null, {
      headerNavModules: JSON.stringify({
        pricing: { enabled: true, requireAuth: false },
        developers: true,
      }),
    })
    try {
      for (const path of ['/pricing', '/developers']) {
        assert.ok(rendered.container.querySelector(`a[href="${path}"]`))
        assert.equal(
          rendered.container.querySelector(`.lmm-home a[href="${path}"]`),
          null
        )
      }
    } finally {
      await unmountHome(rendered)
    }
  })
})

test('home presents the brand without an endpoint picker, vendor names or a routing pitch', async () => {
  const rendered = await renderHome(null)
  try {
    const home = rendered.container.querySelector('.lmm-home')
    assert.ok(home)
    assert.equal(
      home.querySelector('[data-protocol],.lmm-endpoints,.lmm-protocols'),
      null
    )
    assert.doesNotMatch(
      home.textContent ?? '',
      /One API|Many models|OpenAI|Claude|Gemini|中转|多种模型/i
    )
    assert.equal(
      rendered.container.querySelectorAll('a[href^="/sign-in"]').length,
      1
    )
  } finally {
    await unmountHome(rendered)
  }
})

test('removes only the homepage footer rules link', async () => {
  const rendered = await renderHome(null, { includeSharedFooter: true })
  try {
    const footer = rendered.container.querySelector('footer')
    assert.ok(footer)
    assert.equal(
      footer.querySelector('a[href="https://msg.lmm.best/rules"]'),
      null
    )
    for (const path of ['/support', '/privacy-policy', '/ssmcp-preview']) {
      assert.ok(footer.querySelector(`a[href="${path}"]`), path)
    }
    await act(async () => {
      await rendered.router.navigate({ to: '/pricing' })
      await flushEffects()
    })
    assert.ok(
      rendered.container.querySelector(
        'footer a[href="https://msg.lmm.best/rules"]'
      )
    )
  } finally {
    await unmountHome(rendered)
  }
})

describe('Primary account action', () => {
  test('keeps the single signed-in account menu last, after the mobile navigation and console action', async () => {
    const rendered = await renderHome({ id: 11, username: 'customer', role: 1 })
    try {
      const nav = rendered.container.querySelector('header nav')
      assert.ok(nav)
      const profiles = nav.querySelectorAll<HTMLButtonElement>(
        'button[aria-label="Profile"]'
      )
      assert.equal(profiles.length, 1)
      const profile = profiles[0]
      const mobileMenu = nav.querySelector(
        '[aria-controls="public-mobile-navigation"]'
      )
      const consoleAction = nav.querySelector('[data-account-action]')
      assert.ok(mobileMenu)
      assert.ok(consoleAction)
      assert.ok(
        mobileMenu.compareDocumentPosition(profile) &
          Node.DOCUMENT_POSITION_FOLLOWING
      )
      assert.ok(
        consoleAction.compareDocumentPosition(profile) &
          Node.DOCUMENT_POSITION_FOLLOWING
      )
      assert.equal(nav.lastElementChild?.lastElementChild, profile)
    } finally {
      await unmountHome(rendered)
    }
  })
  test('keeps the guest account action in the header and the artwork free of navigation', async () => {
    const rendered = await renderHome(null)
    try {
      const actions = rendered.container.querySelectorAll(
        'header a[data-account-action]'
      )
      assert.equal(
        actions[0]?.getAttribute('href'),
        '/sign-in?redirect=%2Fdashboard'
      )
      assert.equal(actions[0]?.textContent?.trim(), 'Sign in')
      const home = rendered.container.querySelector('.lmm-home')
      assert.ok(home)
      assert.equal(home.querySelector('a'), null)
      assert.equal(home.textContent?.includes('Tool market'), false)
      assert.equal(rendered.container.textContent?.includes('ssmcpd'), false)
      assert.ok(rendered.container.querySelector('a[href="/"][aria-label]'))
      assert.equal(actions.length, 1)
    } finally {
      await unmountHome(rendered)
    }
  })

  for (const statusPending of [true, false]) {
    test(`starts guests at sign-in while status is ${statusPending ? 'pending' : 'ready'}`, async () => {
      const rendered = await renderHome(null, { statusPending })
      try {
        const action = rendered.container.querySelector('[data-account-action]')
        assert.equal(
          action?.getAttribute('href'),
          '/sign-in?redirect=%2Fdashboard'
        )
        assert.equal(action?.textContent?.trim(), 'Sign in')
      } finally {
        await unmountHome(rendered)
      }
    })
  }

  test('does not advertise disabled registration', async () => {
    const rendered = await renderHome(null, { registrationEnabled: false })
    try {
      assert.equal(
        rendered.container
          .querySelector('[data-account-action]')
          ?.textContent?.trim(),
        'Sign in'
      )
      assert.equal(rendered.container.querySelector('a[href="/sign-up"]'), null)
    } finally {
      await unmountHome(rendered)
    }
  })

  for (const complete of [false, true]) {
    test(`opens the console for a customer with ${complete ? 'completed' : 'unfinished'} setup`, async () => {
      const rendered = await renderHome({
        id: 11,
        username: 'customer',
        role: 1,
        onboarding: {
          activation_complete: complete,
          credential_complete: complete,
          first_request_complete: complete,
          stage: complete ? 'complete' : 'activate',
        },
      })
      try {
        assert.equal(
          rendered.container.querySelectorAll('[data-account-action]').length,
          1
        )
        const action = rendered.container.querySelector<HTMLAnchorElement>(
          'header a[data-account-action]'
        )
        assert.ok(action)
        assert.equal(action.textContent?.trim(), 'Open console')
        await act(async () => {
          action.click()
          await flushEffects()
        })
        assert.equal(rendered.router.state.location.pathname, '/dashboard')
      } finally {
        await unmountHome(rendered)
      }
    })
  }

  for (const [preferred, expected] of [
    ['/profile', '/profile'],
    ['/channels', '/dashboard'],
  ]) {
    test(`applies the account landing preference ${preferred} within its permissions`, async () => {
      const rendered = await renderHome({
        id: 12,
        username: 'customer',
        role: 1,
        sidebar_modules: JSON.stringify({
          modules: {},
          preferences: { default_route: preferred },
        }),
      })
      try {
        assert.equal(
          rendered.container
            .querySelector('[data-account-action]')
            ?.getAttribute('href'),
          expected
        )
      } finally {
        await unmountHome(rendered)
      }
    })
  }
})
