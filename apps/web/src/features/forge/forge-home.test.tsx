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
      component: () => null,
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

test('preserves the configured site identity and footer', async () => {
  const rendered = await renderHome(null, {
    systemName: 'Community API',
    footerHtml: '<strong>Operator footer</strong>',
    includeSharedFooter: true,
  })
  try {
    assert.equal(document.title, 'Community API')
    assert.equal(
      rendered.container
        .querySelector('.lmm-core-steps')
        ?.getAttribute('aria-label'),
      'Explore Community API'
    )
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

for (const reduced of [false, true]) {
  test(`the global homepage keeps its showcase and connection guide with reduced motion ${reduced}`, async () => {
    reducedMotion = reduced
    const rendered = await renderHome(null)
    try {
      const home = rendered.container.querySelector('.lmm-home')
      assert.ok(home)
      assert.equal(home.querySelectorAll('h1').length, 1)
      assert.equal(
        home.querySelector('#lmm-home-title')?.textContent,
        'AI tools. One community hub.'
      )
      assert.equal(
        home.querySelector('#lmm-connect-title')?.textContent,
        'Connect in three steps'
      )
      assert.match(home.textContent ?? '', /Frontier AI Technology Watch/)
      assert.equal(home.querySelectorAll('[data-cinema-panel]').length, 5)
      assert.ok(home.querySelector('[data-motion-toggle]'))
      assert.ok(home.querySelector('.lmm-provider-list'))
      for (const path of [
        '/ssmcp',
        '/store',
        '/pricing',
        '/developers',
        '/ai-directory',
      ]) {
        const link: HTMLAnchorElement | null =
          home.querySelector<HTMLAnchorElement>(`a[href="${path}"]`)
        assert.ok(link, path)
        assert.ok(link.textContent?.trim(), path)
      }
      assert.ok(home.querySelector('.lmm-home-footer'))
      for (const selector of [
        'a[href="/tool-market"]',
        'a[href="/about"]',
        '.lmm-assistant-section',
        '.lmm-webmcp-note',
        '.home-directory-link',
      ]) {
        assert.equal(home.querySelector(selector), null, selector)
      }
      const apiKeyChoice = Array.from(
        home.querySelectorAll<HTMLButtonElement>('button')
      ).find((button) =>
        button.textContent?.includes('Other clients / API key')
      )
      assert.ok(apiKeyChoice)
      await act(async () => {
        apiKeyChoice.click()
        await flushEffects()
      })
      assert.ok(home.querySelector('.forge-home-code-card'))
      assert.ok(home.querySelector('[data-story]'))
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
        'AI tools. One community hub.'
      )
      assert.ok(rendered.container.querySelector('#lmm-connect-title'))
    } finally {
      await unmountHome(rendered)
      await i18n.changeLanguage('en')
    }
  })
}

describe('ForgeHome configured destinations', () => {
  test('respects disabled public navigation across the shell and remaining homepage links', async () => {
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
      assert.ok(rendered.container.querySelector('a[href="/ssmcp"]'))
    } finally {
      await unmountHome(rendered)
    }
  })

  for (const requireAuth of [false, true]) {
    test(`the pricing action ${requireAuth ? 'requires sign-in' : 'opens public pricing'}`, async () => {
      const rendered = await renderHome(null, {
        headerNavModules: JSON.stringify({
          pricing: { enabled: true, requireAuth },
        }),
      })
      try {
        const pricing = Array.from(
          rendered.container.querySelectorAll<HTMLAnchorElement>('.lmm-home a')
        ).find((link) => link.textContent?.includes('View pricing'))
        assert.ok(pricing)
        assert.equal(
          pricing.getAttribute('href'),
          requireAuth ? '/sign-in?redirect=%2Fpricing' : '/pricing'
        )
      } finally {
        await unmountHome(rendered)
      }
    })
  }
})

describe('Primary account action', () => {
  test('leads with SSMCP and keeps a separate sign-in action', async () => {
    const rendered = await renderHome(null)
    try {
      const actions = rendered.container.querySelectorAll(
        '.lmm-intro-actions a'
      )
      assert.equal(actions[0]?.getAttribute('href'), '/ssmcp')
      assert.ok(actions[0]?.textContent?.includes('Open ssmcpd'))
      assert.equal(
        actions[1]?.getAttribute('href'),
        '/sign-in?redirect=%2Fdashboard'
      )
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
        const action = rendered.container.querySelector<HTMLAnchorElement>(
          '[data-account-action]'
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
