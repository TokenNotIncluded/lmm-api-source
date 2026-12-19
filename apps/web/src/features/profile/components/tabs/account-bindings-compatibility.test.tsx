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

import type { UserProfile } from '../../types'

const domWindow = new Window()
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'HTMLInputElement',
  'HTMLButtonElement',
  'SVGSVGElement',
  'MouseEvent',
  'FocusEvent',
  'getComputedStyle',
  'SVGElement',
  'Node',
  'Element',
  'Event',
  'CustomEvent',
  'MutationObserver',
  'requestAnimationFrame',
  'cancelAnimationFrame',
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
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { AccountBindingsTab } = await import('./account-bindings-tab')
const { api } = await import('@/lib/api')

const { useAuthStore } = await import('@/stores/auth-store')
const originalGet = api.get
const originalDelete = api.delete
const reactTestGlobals = globalThis as typeof globalThis & {
  IS_REACT_ACT_ENVIRONMENT?: boolean
}
reactTestGlobals.IS_REACT_ACT_ENVIRONMENT = true

const i18n = createInstance()
await i18n.use(initReactI18next).init({
  lng: 'en',
  resources: { en: { translation: {} } },
})

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((nextResolve) => {
    resolve = nextResolve
  })
  return { promise, resolve }
}

async function flushQueries() {
  await new Promise((resolve) => setTimeout(resolve, 10))
}

async function waitForCondition(
  condition: () => boolean,
  failureMessage: string
): Promise<void> {
  const deadline = Date.now() + 1500
  while (!condition()) {
    if (Date.now() >= deadline) {
      throw new Error(`${failureMessage}: ${document.body.textContent}`)
    }
    await new Promise((resolve) => setTimeout(resolve, 5))
  }
}

function cachedStatus() {
  return {
    github_oauth: true,
    github_client_id: 'client-id',
    backend_capabilities: {
      bounty_notifications: true,
      bounty_challenge_cancel: true,
      bounty_public_read: true,
      self_oauth_unbind: true,
      responses_websocket: true,
    },
  }
}

function customOAuthStatus() {
  return {
    ...cachedStatus(),
    custom_oauth_providers: [
      {
        id: 42,
        name: 'Acme SSO',
        slug: 'acme-sso',
        icon: 'link',
        client_id: 'client-id',
        authorization_endpoint: 'https://sso.example.test/authorize',
        scopes: 'openid',
      },
    ],
  }
}

function misconfiguredOAuthStatus() {
  return {
    github_oauth: true,
    discord_oauth: true,
    oidc_enabled: true,
    telegram_oauth: true,
    linuxdo_oauth: true,
    custom_oauth_providers: [
      {
        id: 43,
        name: 'Incomplete SSO',
        slug: 'incomplete-sso',
        icon: 'link',
        client_id: '',
        authorization_endpoint: '',
        scopes: 'openid',
      },
    ],
  }
}

const profile: UserProfile = {
  id: 7,
  username: 'compat-user',
  display_name: 'Compat User',
  role: 1,
  email: 'compat@example.com',
  group: 'default',
  quota: 100,
  used_quota: 0,
  request_count: 0,
  status: 1,
  aff_count: 0,
  aff_quota: 0,
  aff_history_quota: 0,
  created_time: 0,
  github_id: 'github-user-id',
}

async function renderBindings(
  queryClient: InstanceType<typeof QueryClient>,
  currentProfile: UserProfile = profile
) {
  const container = document.createElement('div')
  document.body.append(container)
  const root = createRoot(container)
  await act(async () => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <AccountBindingsTab profile={currentProfile} onUpdate={() => undefined} />
        </I18nextProvider>
      </QueryClientProvider>
    )
    await flushQueries()
  })
  return { container, root }
}

function buttonsWithText(text: string) {
  return [...document.querySelectorAll('button')].filter(
    (button) => button.textContent?.trim() === text
  ) as HTMLButtonElement[]
}

afterEach(() => {
  api.get = originalGet
  api.delete = originalDelete
  window.localStorage.clear()
  document.body.replaceChildren()
})

after(() => domWindow.close())

describe('native-only account binding entry', () => {
  test('hides binding actions whose required OAuth configuration is missing', async () => {
    const status = { ...misconfiguredOAuthStatus(), native_account_bindings: false }
    const response = deferred<{ data: { success: boolean; data: typeof status } }>()
    api.get = (async (url) => {
      if (url === '/api/status') {
        return response.promise
      }
      return { data: { success: true, data: [] } }
    }) as typeof api.get

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    })
    const key = ['status', 'anonymous']
    queryClient.setQueryData(key, { ...status, native_account_bindings: true })
    const { root } = await renderBindings(queryClient)
    await act(async () => {
      response.resolve({ data: { success: true, data: status } })
      await waitForCondition(
        () => queryClient.getQueryData<typeof status>(key)?.native_account_bindings === false,
        'live status did not disable account binding'
      )
      await flushQueries()
    })

    const linked = document.querySelector('[aria-label="Linked sign-in accounts"]')
    assert.ok(linked?.textContent?.includes('Disabled'))
    for (const provider of [
      'GitHub',
      'Discord',
      'OIDC',
      'Telegram',
      'LinuxDO',
      'Incomplete SSO',
    ]) {
      assert.equal(
        document.body.textContent?.includes(provider),
        false,
        `unexpected binding provider: ${provider}`
      )
    }
    assert.equal(buttonsWithText('Bind').length, 0)

    await act(async () => root.unmount())
    queryClient.clear()
  })

  test('does not render or call built-in unbind from stale capabilities after legacy status', async () => {
    const statusResponse = deferred<{
      data: { success: boolean; data: { github_oauth: boolean } }
    }>()
    const deletes: string[] = []
    api.get = (async (url) => {
      if (url === '/api/status') return statusResponse.promise
      return { data: { success: true, data: [] } }
    }) as typeof api.get
    api.delete = (async (url) => {
      deletes.push(url)
      return { data: { success: true, data: null } }
    }) as typeof api.delete
    window.localStorage.setItem('status', JSON.stringify(cachedStatus()))

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    })
    queryClient.setQueryData(['status', 'anonymous'], cachedStatus())
    const { root } = await renderBindings(queryClient)

    assert.equal(buttonsWithText('Unbind').length, 0)
    statusResponse.resolve({
      data: { success: true, data: { github_oauth: true } },
    })
    await act(async () =>
      waitForCondition(
        () =>
          queryClient.isFetching({
            queryKey: ['status', 'anonymous'],
            exact: true,
          }) === 0,
        'legacy status request did not settle'
      )
    )

    assert.equal(buttonsWithText('Unbind').length, 0)
    assert.deepEqual(deletes, [])

    await act(async () => root.unmount())
    queryClient.clear()
  })

  for (const status of [cachedStatus(), customOAuthStatus()]) {
    test('does not revive monolith bindings from configured legacy providers', async () => {
      const requests: string[] = []
      api.get = (async (url) => {
        requests.push(String(url))
        return {
          data: { success: true, data: url === '/api/status' ? status : [] },
        }
      }) as typeof api.get
      const queryClient = new QueryClient({
        defaultOptions: { queries: { retry: false } },
      })
      const { root } = await renderBindings(queryClient)
      await act(async () =>
        waitForCondition(
          () => document.body.textContent?.includes('Email') === true,
          'email binding did not render'
        )
      )
      assert.equal(buttonsWithText('Unbind').length, 0)
      assert.equal(buttonsWithText('Bind').length, 0)
      assert.equal(document.body.textContent?.includes('GitHub'), false)
      assert.equal(document.body.textContent?.includes('Acme SSO'), false)
      assert.equal(requests.includes('/api/user/oauth/bindings'), false)
      assert.ok(document.body.textContent?.includes('Email'))
      await act(async () => root.unmount())
      queryClient.clear()
    })
  }
})

for (const enabled of [true, false]) {
  test(`email binding uses the site's ${enabled ? 'enabled' : 'disabled'} human check without presenting the stored address as verified`, async () => {
    const status = {
      turnstile_check: enabled,
      turnstile_site_key: enabled ? 'test-site-key' : '',
    }
    const widgetOptions: Array<Record<string, unknown>> = []
    const originalWidget = window.turnstile
    window.turnstile = {
      render: (_element, options) => {
        widgetOptions.push(options)
        return widgetOptions.length
      },
    }
    useAuthStore.getState().auth.setBundle({
      access_token: 'synthetic-email-bind-token',
      token_type: 'Bearer',
      access_expires_at: 2000000000,
      user: { id: profile.id, username: profile.username, role: 1 },
      session: {
        sid: 'a'.repeat(64),
        current: true,
        login_method: 'password',
        ip: '',
        user_agent: '',
        created_at: 1,
        last_active_at: 1,
        expires_at: 2000000000,
      },
    })
    api.get = (async () => ({
      data: { success: true, data: status },
    })) as typeof api.get
    const originalPost = api.post
    const requests: Array<{ url: string; body: unknown }> = []
    api.post = (async (url: string, body: unknown) => {
      requests.push({ url, body })
      return { data: { success: !enabled || requests.length > 1 } }
    }) as typeof api.post
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    })
    client.setQueryData(['status', `user:${profile.id}:docs:0`], status)
    const { root, container } = await renderBindings(client)
    try {
      assert.ok(container.textContent?.includes(profile.email ?? 'missing'))
      assert.doesNotMatch(container.textContent ?? '', /\bBound\b|Verified/)
      const [change] = buttonsWithText('Change')
      assert.ok(change)
      await act(async () => change.click())
      const input = document.querySelector<HTMLInputElement>(
        'input[type="email"]'
      )
      assert.equal(input?.value, profile.email)
      const [send] = buttonsWithText('Send')
      assert.ok(send)
      assert.equal(send.disabled, enabled)
      if (enabled) {
        assert.equal(widgetOptions.length, 1)
        await act(async () => send.click())
        assert.equal(requests.length, 0)
        const { callback, 'expired-callback': expire } = widgetOptions[0]
        assert.equal(widgetOptions[0].sitekey, 'test-site-key')
        assert.ok(
          typeof callback === 'function' && typeof expire === 'function'
        )
        await act(async () => callback('synthetic-expiring-token'))
        assert.equal(send.disabled, false)
        await act(async () => expire())
        assert.equal(send.disabled, true)
        await act(async () => callback('synthetic-first-token'))
        await act(async () => send.click())
        assert.equal(send.disabled, true)
        assert.equal(widgetOptions.length, 2)
        const fresh = widgetOptions[1].callback
        assert.ok(typeof fresh === 'function')
        await act(async () => fresh('synthetic-second-token'))
      } else {
        assert.equal(widgetOptions.length, 0)
      }
      await act(async () => send.click())
      const tokens = enabled
        ? ['synthetic-first-token', 'synthetic-second-token']
        : [undefined]
      assert.deepEqual(
        requests,
        tokens.map((turnstile) => ({
          url: '/api/identity/email/verification/request',
          body: { email: profile.email, purpose: 'bind', turnstile },
        }))
      )
      assert.equal(buttonsWithText('60s')[0]?.disabled, true)
      const code = document.querySelector<HTMLInputElement>('#code')
      assert.ok(code)
      const setValue = Object.getOwnPropertyDescriptor(
        HTMLInputElement.prototype,
        'value'
      )?.set
      assert.ok(setValue)
      await act(async () => {
        setValue.call(code, '123456')
        code.dispatchEvent(new Event('input', { bubbles: true }))
      })
      const [bind] = buttonsWithText('Bind Email')
      assert.ok(bind)
      await act(async () => bind.click())
      assert.deepEqual(requests.at(-1), {
        url: '/api/oauth/email/bind',
        body: { email: profile.email, code: '123456' },
      })
    } finally {
      await act(async () => root.unmount())
      client.clear()
      useAuthStore.getState().auth.reset()
      api.post = originalPost
      window.turnstile = originalWidget
    }
  })
}


test('prompts profile-only users to verify without sending a message automatically', async () => {
  api.get = (async () => ({
    data: { success: true, data: cachedStatus() },
  })) as typeof api.get
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const { root } = await renderBindings(client, {
    ...profile,
    recovery_email_verified: false,
  })
  await act(async () => waitForCondition(
    () => buttonsWithText('Verify recovery email').length === 1,
    'verification action did not render'
  ))
  assert.equal(buttonsWithText('Change').length, 0)
  assert.equal(document.querySelector('[role=dialog]'), null)
  await act(async () => root.unmount())
  client.clear()
})
