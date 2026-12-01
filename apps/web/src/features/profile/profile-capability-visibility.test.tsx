/*
Copyright (C) 2023-2026 QuantumNous

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.
*/
import assert from 'node:assert/strict'
import { after, afterEach, describe, test } from 'node:test'

import { Window } from 'happy-dom'

import { installSupportedAuthBrowser } from '@/test-support/supported-auth-browser'

const domWindow = new Window({
  url: 'https://console.example.test/profile?tab=security#passkey',
})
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
  'HTMLElement',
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
installSupportedAuthBrowser({ window: domWindow })

const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const previousAuth = useAuthStore.getState().auth
const { ProfilePasskeyCapability } = await import('./index')
const { ReferralOverviewCard } =
  await import('./components/referral-overview-card')

const originalGet = api.get
const originalPost = api.post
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

async function flushEffects() {
  await new Promise((resolve) => setTimeout(resolve, 20))
}

afterEach(() => {
  useAuthStore.setState({ auth: previousAuth })
  api.get = originalGet
  api.post = originalPost
  api.delete = originalDelete
  document.body.replaceChildren()
})

after(() => domWindow.close())

function authenticate() {
  useAuthStore.getState().auth.setBundle({
    access_token: 'synthetic-profile-access',
    token_type: 'Bearer',
    access_expires_at: 2000000000,
    user: { id: 501, username: 'synthetic-profile-user', role: 1 },
    session: {
      sid: 'synthetic-profile-session',
      current: true,
      login_method: 'passkey',
      ip: '127.0.0.1',
      user_agent: 'synthetic',
      created_at: 1,
      last_active_at: 1,
      expires_at: 2000000000,
    },
  })
}

describe('profile passkey capability visibility', () => {
  test('mounts Passkey only after live status explicitly enables it', async () => {
    authenticate()
    const gets: string[] = []
    api.get = (async (url) => {
      gets.push(url)
      return {
        data: {
          success: true,
          data: {
            enabled: false,
            management: 'core_recent_session',
            credentials: [],
            last_used_at: null,
          },
        },
      }
    }) as typeof api.get

    const container = document.createElement('div')
    document.body.append(container)
    const root = createRoot(container)
    const renderCapability = async (
      capabilitiesReady: boolean,
      passkeyLogin: boolean
    ) => {
      await act(async () => {
        root.render(
          <I18nextProvider i18n={i18n}>
            <ProfilePasskeyCapability
              capabilitiesReady={capabilitiesReady}
              passkeyLogin={passkeyLogin}
              loading={false}
            />
          </I18nextProvider>
        )
        await flushEffects()
      })
    }

    await renderCapability(false, true)
    assert.equal(container.textContent?.includes('Passkey Login'), false)
    assert.deepEqual(
      gets.filter((url) => url === '/api/user/passkey'),
      []
    )

    await renderCapability(true, false)
    assert.equal(container.textContent?.includes('Passkey Login'), false)
    assert.deepEqual(
      gets.filter((url) => url === '/api/user/passkey'),
      []
    )

    await renderCapability(true, true)
    assert.equal(container.textContent?.includes('Passkey Login'), true)
    assert.equal(
      gets.filter((url) => url === '/api/user/passkey').length > 0,
      true
    )

    await act(async () => root.unmount())
    container.remove()
  })

  test('lists each Passkey and offers another registration', async () => {
    authenticate()
    api.get = (async (url) => {
      if (url !== '/api/user/passkey') {
        throw new Error(`Unexpected request: ${url}`)
      }
      return {
        data: {
          success: true,
          data: {
            enabled: true,
            management: 'core_recent_session',
            last_used_at: null,
            credentials: [
              {
                id: '11',
                name: 'Laptop',
                created_at: '2026-09-22T10:00:00Z',
                last_used_at: null,
              },
              {
                id: '12',
                name: 'Phone',
                created_at: '2026-09-23T10:00:00Z',
                last_used_at: null,
              },
            ],
          },
        },
      }
    }) as typeof api.get

    const container = document.createElement('div')
    document.body.append(container)
    const root = createRoot(container)
    await act(async () => {
      root.render(
        <I18nextProvider i18n={i18n}>
          <ProfilePasskeyCapability
            capabilitiesReady
            passkeyLogin
            loading={false}
          />
        </I18nextProvider>
      )
      await flushEffects()
    })

    assert.match(container.textContent ?? '', /Add Passkey/)
    assert.match(container.textContent ?? '', /Laptop/)
    assert.match(container.textContent ?? '', /Phone/)
    assert.ok(container.querySelector('button[aria-label="Remove Laptop"]'))
    const removePhone = container.querySelector<HTMLButtonElement>(
      'button[aria-label="Remove Phone"]'
    )
    assert.ok(removePhone)
    await act(async () => removePhone.click())
    assert.match(
      document.body.textContent ?? '',
      /Phone: Removing this Passkey signs out your other sessions\. At least one other sign-in method must remain available/
    )

    await act(async () => root.unmount())
    container.remove()
  })

  test('offers reauthentication in the Passkey removal dialog', async () => {
    authenticate()
    api.get = (async () => ({
      data: {
        success: true,
        data: {
          enabled: true,
          management: 'core_recent_session',
          credentials: [
            {
              id: '8',
              name: 'Phone',
              created_at: '2026-11-01T12:00:00Z',
              last_used_at: null,
            },
          ],
        },
      },
    })) as typeof api.get
    const calls: string[] = []
    api.delete = (async (url: string) => {
      calls.push(url)
      throw Object.assign(new Error('Request failed with status code 403'), {
        isAxiosError: true,
        response: { status: 403, data: { code: 'PASSKEY_SIGN_IN_REQUIRED' } },
      })
    }) as typeof api.delete

    const container = document.createElement('div')
    document.body.append(container)
    const root = createRoot(container)
    try {
      await act(async () => {
        root.render(
          <I18nextProvider i18n={i18n}>
            <ProfilePasskeyCapability
              capabilitiesReady
              passkeyLogin
              loading={false}
            />
          </I18nextProvider>
        )
      })
      const remove = container.querySelector<HTMLButtonElement>(
        'button[aria-label="Remove Phone"]'
      )
      assert.ok(remove)
      await act(async () => remove.click())
      const dialog = document.querySelector('[role="alertdialog"]')
      assert.ok(dialog)
      const confirm = Array.from(dialog.querySelectorAll('button')).find(
        (button) => button.textContent === 'Remove'
      )
      assert.ok(confirm)
      await act(async () => confirm.click())
      assert.deepEqual(calls, ['/api/user/passkey/8'])
      const signIn =
        dialog.querySelector<HTMLAnchorElement>('a[href*="reauth"]')
      assert.ok(signIn)
      const target = new URL(signIn.href)
      assert.equal(target.searchParams.get('reauth'), '1')
      assert.equal(
        target.searchParams.get('redirect'),
        '/profile?tab=security#passkey'
      )
    } finally {
      await act(async () => root.unmount())
    }
  })

  test('offers reauthentication and returns to the profile after Core denies registration', async () => {
    authenticate()
    let credentialRequests = 0
    const capabilities = [
      [domWindow, 'isSecureContext', true],
      [domWindow, 'PublicKeyCredential', class {}],
      [
        navigator,
        'credentials',
        {
          create: async () => {
            credentialRequests++
            return null
          },
          get: async () => null,
        },
      ],
    ] as const
    const originalCapabilities = capabilities.map(([target, key, value]) => {
      const descriptor = Object.getOwnPropertyDescriptor(target, key)
      Object.defineProperty(target, key, { configurable: true, value })
      return descriptor
    })
    api.get = (async () => ({
      data: {
        success: true,
        data: {
          enabled: false,
          management: 'core_recent_session',
          credentials: [],
        },
      },
    })) as typeof api.get
    const calls: string[] = []
    api.post = (async (url: string) => {
      calls.push(url)
      throw Object.assign(new Error('Request failed with status code 403'), {
        isAxiosError: true,
        response: { status: 403, data: { code: 'AUTH_FORBIDDEN' } },
      })
    }) as typeof api.post

    const container = document.createElement('div')
    document.body.append(container)
    const root = createRoot(container)
    try {
      await act(async () => {
        root.render(
          <I18nextProvider i18n={i18n}>
            <ProfilePasskeyCapability
              capabilitiesReady
              passkeyLogin
              loading={false}
            />
          </I18nextProvider>
        )
      })
      assert.equal(container.querySelector('a[href*="reauth"]'), null)
      const enable = Array.from(container.querySelectorAll('button')).find(
        (button) => button.textContent === 'Enable Passkey'
      )
      assert.ok(enable)
      assert.equal(enable.disabled, false)
      await act(async () => enable.click())

      assert.deepEqual(calls, ['/api/user/passkey/register/begin'])
      assert.equal(credentialRequests, 0)
      assert.equal(
        Array.from(container.querySelectorAll('[role="status"]')).some(
          (element) =>
            element.textContent === 'Sign in again to manage account security.'
        ),
        true
      )
      const signIn =
        container.querySelector<HTMLAnchorElement>('a[href*="reauth"]')
      assert.ok(signIn)
      const target = new URL(signIn.href)
      assert.equal(target.pathname, '/sign-in')
      assert.equal(target.searchParams.get('reauth'), '1')
      assert.equal(
        target.searchParams.get('redirect'),
        '/profile?tab=security#passkey'
      )
    } finally {
      await act(async () => root.unmount())
      capabilities.forEach(([target, key], index) => {
        const descriptor = originalCapabilities[index]
        if (descriptor) Object.defineProperty(target, key, descriptor)
        else Reflect.deleteProperty(target, key)
      })
    }
  })
})

test('rewards retain a useful destination without gifts or check-in', async () => {
  const calls: string[] = []
  api.get = (async (url: string) => {
    calls.push(url)
    throw new Error('A reward overview must not fetch or mutate account data')
  }) as typeof api.get
  const container = document.createElement('div')
  document.body.append(container)
  const root = createRoot(container)
  try {
    await act(async () =>
      root.render(
        <I18nextProvider i18n={i18n}>
          <ReferralOverviewCard />
        </I18nextProvider>
      )
    )
    assert.match(container.textContent ?? '', /Referral Program/)
    assert.match(container.textContent ?? '', /qualifying first cash payment/)
    assert.match(
      container.textContent ?? '',
      /Reward debt never deducts purchased balance/
    )
    assert.equal(container.querySelector('a')?.getAttribute('href'), '/wallet')
    assert.equal(container.querySelector('a')?.textContent, 'Wallet')
    assert.deepEqual(calls, [])
  } finally {
    await act(async () => root.unmount())
  }
})
