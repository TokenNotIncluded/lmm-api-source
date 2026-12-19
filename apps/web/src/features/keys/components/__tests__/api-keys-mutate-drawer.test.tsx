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

import type { ApiKey } from '../../types'

const domWindow = new Window()
const domGlobals = [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'HTMLButtonElement',
  'HTMLInputElement',
  'HTMLFormElement',
  'SVGElement',
  'Node',
  'Element',
  'Event',
  'KeyboardEvent',
  'PointerEvent',
  'MouseEvent',
  'FocusEvent',
  'CustomEvent',
  'MutationObserver',
  'ResizeObserver',
  'requestAnimationFrame',
  'cancelAnimationFrame',
  'getComputedStyle',
] as const

for (const key of domGlobals) {
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: domWindow[key],
  })
}

const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { QueryClient, QueryClientProvider } =
  await import('@tanstack/react-query')
const { useSystemConfigStore, DEFAULT_CURRENCY_CONFIG } =
  await import('@/stores/system-config-store')
const { parseWalletCurrencySettings } = await import('@/lib/currency')
const { useAuthStore } = await import('@/stores/auth-store')
const { api } = await import('@/lib/api')
const { ApiKeysProvider } = await import('../api-keys-provider')
const { ApiKeysMutateDrawer } = await import('../api-keys-mutate-drawer')

const i18n = createInstance()
await i18n.use(initReactI18next).init({
  lng: 'en',
  resources: { en: { translation: {} } },
})

const reactTestGlobals = globalThis as typeof globalThis & {
  IS_REACT_ACT_ENVIRONMENT?: boolean
}
reactTestGlobals.IS_REACT_ACT_ENVIRONMENT = true

type ApiMethod = (url: string, data?: unknown) => Promise<{ data: unknown }>
type MockableApi = {
  get: ApiMethod
  post: ApiMethod
  put: ApiMethod
}
type RenderedDrawer = {
  host: HTMLDivElement
  queryClient: InstanceType<typeof QueryClient>
  root: ReturnType<typeof createRoot>
}

const apiClient = api as unknown as MockableApi
const originalGet = apiClient.get
const originalPost = apiClient.post
const originalPut = apiClient.put
let renderedDrawer: RenderedDrawer | null = null

function installApiFixtures(createdPayloads: Array<Record<string, unknown>>) {
  apiClient.get = async (url) => {
    switch (url) {
      case '/api/status':
        return {
          data: {
            data: {
              default_use_auto_group: true,
              currency_unit: 'credit',
              credits_per_usd: 500000,
              cny_per_usd: 7.2,
              legacy_pricing_units_per_usd: 1,
              quota_per_unit: 500000,
            },
          },
        }
      case '/api/user/models':
        return { data: { success: true, data: [] } }
      case '/api/user/self/groups':
        return {
          data: {
            success: true,
            data: {
              auto: { desc: 'Automatic routing', ratio: 'auto' },
              default: { desc: 'Standard access', ratio: 1 },
              vip: { desc: 'Priority access', ratio: 2 },
            },
          },
        }
      case '/api/token/auto-groups':
        return {
          data: {
            success: true,
            data: { groups: ['vip', 'default'], max_count: 3 },
          },
        }
      default:
        throw new Error(`Unexpected GET ${url}`)
    }
  }
  apiClient.post = async (url, data) => {
    assert.equal(url, '/api/token/')
    assert.ok(data && typeof data === 'object')
    createdPayloads.push(data as Record<string, unknown>)
    return { data: { success: true, data: {} } }
  }
}

async function waitForCondition(
  condition: () => boolean,
  failureMessage: string
): Promise<void> {
  if (condition()) return

  await new Promise<void>((resolve, reject) => {
    const observer = new MutationObserver(() => {
      if (!condition()) return
      clearTimeout(timeoutId)
      observer.disconnect()
      resolve()
    })
    const timeoutId = setTimeout(() => {
      observer.disconnect()
      reject(new Error(`${failureMessage}: ${document.body.textContent}`))
    }, 1500)

    observer.observe(document, {
      attributes: true,
      childList: true,
      characterData: true,
      subtree: true,
    })
  })
}

async function renderCreateDrawer(
  currentRow?: ApiKey,
  neutralAuto = false,
  initialGroups?: Record<string, { desc: string; ratio: number | string }>
): Promise<void> {
  const host = document.createElement('div')
  document.body.append(host)
  const root = createRoot(host)
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  const freshAt = Date.now() + 60_000
  queryClient.setQueryData(
    ['status'],
    { default_use_auto_group: true },
    { updatedAt: freshAt }
  )
  queryClient.setQueryData(
    [
      'user-models',
      useAuthStore.getState().auth.user?.id,
      useAuthStore.getState().auth.session?.sid,
    ],
    { success: true, data: [] },
    { updatedAt: freshAt }
  )
  queryClient.setQueryData(
    ['user-groups'],
    {
      success: true,
      data: initialGroups ?? {
        auto: { desc: 'Automatic routing', ratio: 'auto' },
        default: { desc: 'Standard access', ratio: 1 },
        vip: { desc: 'Priority access', ratio: 2 },
      },
    },
    { updatedAt: freshAt }
  )
  queryClient.setQueryData(
    ['token-auto-groups'],
    {
      success: true,
      data: { groups: ['vip', 'default'], max_count: 3 },
    },
    { updatedAt: freshAt }
  )
  if (neutralAuto) {
    queryClient.setQueryData(
      ['user-groups'],
      {
        success: true,
        data: { auto: { desc: 'Automatic routing', ratio: 'model-specific' } },
      },
      { updatedAt: freshAt }
    )
    queryClient.setQueryData(
      ['token-auto-groups'],
      { success: true, data: { groups: ['auto'], max_count: 16 } },
      { updatedAt: freshAt }
    )
  }
  renderedDrawer = { host, queryClient, root }

  await act(async () =>
    root.render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <ApiKeysProvider>
            <ApiKeysMutateDrawer
              open
              currentRow={currentRow}
              onOpenChange={() => undefined}
            />
          </ApiKeysProvider>
        </I18nextProvider>
      </QueryClientProvider>
    )
  )
  await act(async () =>
    waitForCondition(() => {
      return (
        findButton(currentRow ? 'Save changes' : 'Select a group', false) !==
        null
      )
    }, 'API key drawer did not finish initializing')
  )
}

function findButton(text: string, required: true): HTMLButtonElement
function findButton(text: string, required: false): HTMLButtonElement | null
function findButton(text: string, required = true): HTMLButtonElement | null {
  const button = [
    ...document.querySelectorAll<HTMLButtonElement>('button'),
  ].find((candidate) => candidate.textContent?.includes(text))
  if (required) assert.ok(button, `Expected button containing "${text}"`)
  return button ?? null
}

function getControlByLabel<T extends HTMLElement>(labelText: string): T {
  const label = [...document.querySelectorAll<HTMLLabelElement>('label')].find(
    (candidate) => candidate.textContent?.trim() === labelText
  )
  assert.ok(label, `Expected label "${labelText}"`)
  assert.ok(label.htmlFor)
  const control =
    label.control ??
    label
      .closest('[data-slot="form-item"]')
      ?.querySelector<HTMLElement>(
        '[data-slot="form-control"], input, textarea, button[role="combobox"], [role="group"]'
      )
  assert.ok(control)
  return control as T
}

async function changeInput(input: HTMLInputElement, value: string) {
  await act(async () => {
    const valueSetter = Object.getOwnPropertyDescriptor(
      domWindow.HTMLInputElement.prototype,
      'value'
    )?.set
    assert.ok(valueSetter)
    valueSetter.call(input, value)
    input.dispatchEvent(
      new domWindow.Event('input', { bubbles: true }) as unknown as Event
    )
  })
}

async function selectComboboxOption(
  trigger: HTMLButtonElement,
  optionDescription: string
) {
  await act(async () => trigger.click())
  const option = [
    ...document.querySelectorAll<HTMLElement>('[data-slot="command-item"]'),
  ].find((candidate) => candidate.textContent?.includes(optionDescription))
  assert.ok(option, `Expected option containing "${optionDescription}"`)
  await act(async () => option.click())
}

test('copies distinct protocol addresses and a read-only quota query with a placeholder key', async () => {
  const payloads: Array<Record<string, unknown>> = []
  installApiFixtures(payloads)
  const fixtureGet = apiClient.get
  apiClient.get = async (url) =>
    url === '/api/status'
      ? {
          data: {
            data: {
              server_address: 'https://public.example.test/gateway/v1/',
              default_use_auto_group: true,
            },
          },
        }
      : fixtureGet(url)
  const copied: string[] = []
  const originalWrite = navigator.clipboard.writeText
  navigator.clipboard.writeText = async (text) => {
    copied.push(text)
  }
  try {
    await renderCreateDrawer()
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 30))
    })
    const addresses = document.querySelector(
      'section[aria-label="API Addresses"]'
    )
    assert.ok(addresses)
    const quickCopy = addresses.querySelector<HTMLButtonElement>(
      'button[aria-label="Copy Base URL"]'
    )
    const toggle = addresses.querySelector<HTMLButtonElement>(
      'button[aria-expanded]'
    )
    assert.ok(quickCopy && toggle)
    assert.equal(toggle.getAttribute('aria-expanded'), 'false')
    await act(async () => quickCopy.click())
    assert.equal(copied.at(-1), 'https://public.example.test/gateway/v1')
    await act(async () => toggle.click())
    assert.equal(toggle.getAttribute('aria-expanded'), 'true')
    const buttons = [
      ...addresses.querySelectorAll<HTMLButtonElement>(
        '[data-slot="collapsible-content"] button[aria-label]'
      ),
    ]
    const cases = [
      ['OpenAI Chat Completions · Base URL', '/v1'],
      ['OpenAI Chat Completions · Endpoint', '/v1/chat/completions'],
      ['OpenAI Responses · Base URL', '/v1'],
      ['OpenAI Responses · Endpoint', '/v1/responses'],
      ['Anthropic Messages · Base URL', ''],
      ['Anthropic Messages · Endpoint', '/v1/messages'],
      ['Gemini · REST base URL', '/v1beta'],
      ['Gemini · Endpoint', '/v1beta/models/MODEL_ID:generateContent'],
      [
        'Gemini · Streaming endpoint',
        '/v1beta/models/MODEL_ID:streamGenerateContent?alt=sse',
      ],
    ]
    assert.equal(buttons.length, cases.length)
    for (const [label, path] of cases) {
      const button = buttons.find(
        (item) => item.getAttribute('aria-label') === `Copy ${label}`
      )
      assert.ok(button && !button.disabled, label)
      await act(async () => button.click())
      assert.equal(copied.at(-1), `https://public.example.test/gateway${path}`)
    }
    const details = addresses.querySelector('details')
    assert.ok(details)
    details.open = true
    await act(async () => {
      findButton('Copy quota query', true).click()
    })
    assert.equal(
      copied.at(-1),
      "curl 'https://public.example.test/gateway/v1/usage' \\\n  -H 'Authorization: Bearer API_KEY'"
    )
    assert.match(details.textContent ?? '', /scope=token, currency=USD/)
    assert.match(details.textContent ?? '', /GET \/core\/v1\/pricing\/public/)
    assert.match(details.textContent ?? '', /Public prices follow the site/)
    assert.doesNotMatch(
      details.textContent ?? '',
      /GET \/v1\/pricing|pricing uses normal relay authentication/
    )
    assert.match(details.textContent ?? '', /used_today uses retained UTC logs/)
    assert.equal(payloads.length, 0)
  } finally {
    navigator.clipboard.writeText = originalWrite
  }
})

afterEach(async () => {
  apiClient.get = originalGet
  apiClient.post = originalPost
  apiClient.put = originalPut
  domWindow.localStorage.clear()
  if (renderedDrawer) {
    await act(async () => renderedDrawer?.root.unmount())
    renderedDrawer.queryClient.clear()
    renderedDrawer.host.remove()
    renderedDrawer = null
  }
  document.body.replaceChildren()
})

after(() => {
  domWindow.close()
})

test('model-picker business failures are explicit and a retry restores options', async () => {
  const payloads: Array<Record<string, unknown>> = []
  installApiFixtures(payloads)
  const get = apiClient.get
  apiClient.get = async (url) =>
    url === '/api/user/models' ? { data: { success: false } } : get(url)
  await renderCreateDrawer()
  await act(async () => findButton('Advanced Settings', true).click())
  const queryClient = renderedDrawer!.queryClient
  const { user, session } = useAuthStore.getState().auth
  const queryKey = ['user-models', user?.id, session?.sid]
  await act(async () => queryClient.invalidateQueries({ queryKey }))
  await act(async () =>
    waitForCondition(
      () =>
        (document.body.textContent ?? '').includes('Failed to load enabled models'),
      'model picker did not report the API failure'
    )
  )
  assert.doesNotMatch(
    document.body.innerHTML,
    /Select models \(empty for allow all\)/
  )

  apiClient.get = async (url) =>
    url === '/api/user/models'
      ? { data: { success: true, data: ['fixture-model'] } }
      : get(url)
  await act(async () => findButton('Retry', true).click())
  await act(async () =>
    waitForCondition(
      () =>
        (document.body.textContent ?? '').includes('Failed to load enabled models') === false,
      'model picker did not recover after retry'
    )
  )
  assert.match(document.body.innerHTML, /Select models \(empty for allow all\)/)
  assert.deepEqual(payloads, [])
})

describe('API keys mutate drawer Auto group integration', () => {
  test('inherits the root Auto order and sends an empty override for every batch-created key', async () => {
    const createdPayloads: Array<Record<string, unknown>> = []
    installApiFixtures(createdPayloads)
    await renderCreateDrawer()

    const groupTrigger = getControlByLabel<HTMLButtonElement>('Group')
    await selectComboboxOption(groupTrigger, 'Automatic routing')
    assert.equal(groupTrigger.textContent?.includes('auto'), true)
    assert.equal(
      document.body.textContent?.includes(
        'Using the complete global Auto order (2 groups)'
      ),
      true
    )
    assert.deepEqual(
      [
        ...document.querySelectorAll(
          'button[aria-label^="Move "][aria-label$=" up"]'
        ),
      ].map((item) => item.getAttribute('aria-label')),
      ['Move vip up', 'Move default up']
    )
    assert.equal(findButton('Restore global Auto', true).disabled, true)

    await changeInput(getControlByLabel<HTMLInputElement>('Name'), 'batch')
    await changeInput(getControlByLabel<HTMLInputElement>('Quantity'), '2')
    await act(async () => findButton('Create API Key', true).click())
    await act(async () =>
      waitForCondition(
        () => createdPayloads.length === 2,
        'batch API keys were not created'
      )
    )

    assert.equal(createdPayloads.length, 2)
    assert.equal(createdPayloads[0]?.name, 'batch')
    for (const payload of createdPayloads) {
      assert.equal(payload.group, 'auto')
      assert.deepEqual(payload.auto_groups, [])
      assert.equal(payload.cross_group_retry, true)
    }
  })

  test('preserves an unsaved custom order and mode after Auto to ordinary to Auto changes', async () => {
    const createdPayloads: Array<Record<string, unknown>> = []
    installApiFixtures(createdPayloads)
    await renderCreateDrawer()

    await selectComboboxOption(
      getControlByLabel<HTMLButtonElement>('Group'),
      'Automatic routing'
    )
    const moveDefault = document.querySelector<HTMLButtonElement>(
      'button[aria-label="Move default up"]'
    )
    assert.ok(moveDefault)
    await act(async () => moveDefault.click())
    assert.deepEqual(
      [
        ...document.querySelectorAll(
          'button[aria-label^="Move "][aria-label$=" up"]'
        ),
      ].map((item) => item.getAttribute('aria-label')),
      ['Move default up', 'Move vip up']
    )
    const removeDefault = document.querySelector<HTMLButtonElement>(
      'button[aria-label="Remove default"]'
    )
    assert.ok(removeDefault)
    await act(async () => removeDefault.click())

    assert.ok(document.querySelector('button[aria-label="Remove vip"]'))
    assert.equal(
      document.body.textContent?.includes('1 / 3 groups selected'),
      true
    )
    assert.equal(findButton('Restore global Auto', true).disabled, false)

    const groupTrigger = getControlByLabel<HTMLButtonElement>('Group')
    await selectComboboxOption(groupTrigger, 'Standard access')
    assert.equal(
      document.querySelector('button[aria-label="Remove vip"]'),
      null
    )
    await selectComboboxOption(groupTrigger, 'Automatic routing')

    assert.ok(document.querySelector('button[aria-label="Remove vip"]'))
    assert.equal(
      document.body.textContent?.includes('1 / 3 groups selected'),
      true
    )
    assert.equal(findButton('Restore global Auto', true).disabled, false)

    await changeInput(getControlByLabel<HTMLInputElement>('Name'), 'custom')
    await act(async () => findButton('Create API Key', true).click())
    await act(async () =>
      waitForCondition(
        () => createdPayloads.length === 1,
        'custom-order API key was not created'
      )
    )
    assert.deepEqual(createdPayloads[0]?.auto_groups, ['vip'])
  })
})

test('creation waits for an explicit group even when Auto is the server default', async () => {
  const payloads: Array<Record<string, unknown>> = []
  installApiFixtures(payloads)
  await renderCreateDrawer()
  await changeInput(
    getControlByLabel<HTMLInputElement>('Name'),
    'Explicit group'
  )
  const submit = document.querySelector<HTMLButtonElement>(
    '[data-slot="sheet-footer"] button:disabled'
  )
  assert.ok(submit)
  assert.equal(submit.disabled, true)
  await act(async () => submit.click())
  assert.equal(payloads.length, 0)
  await selectComboboxOption(
    getControlByLabel<HTMLButtonElement>('Group'),
    'Standard access'
  )
  assert.equal(findButton('Create API Key', true).disabled, false)
})

test('single creation keeps the one-time secret outside query cache and clears it on close', async () => {
  const payloads: Array<Record<string, unknown>> = []
  installApiFixtures(payloads)
  apiClient.post = async (_url, data) => {
    payloads.push(data as Record<string, unknown>)
    return {
      data: {
        success: true,
        data: {
          id: 51,
          name: 'First device',
          key: 'one-time-test-secret',
          one_time_reveal: true,
        },
      },
    }
  }
  await renderCreateDrawer()
  await selectComboboxOption(
    getControlByLabel<HTMLButtonElement>('Group'),
    'Standard access'
  )
  await changeInput(getControlByLabel<HTMLInputElement>('Name'), 'First device')
  await act(async () => findButton('Create API Key', true).click())
  await act(async () =>
    waitForCondition(
      () => !!document.querySelector('input[aria-label="API Key"]'),
      'one-time result not shown'
    )
  )
  assert.equal(payloads.length, 1)
  assert.equal(payloads[0]?.one_time_reveal, true)
  assert.equal(
    document.querySelector<HTMLInputElement>('input[aria-label="API Key"]')
      ?.value,
    'sk-one-time-test-secret'
  )
  assert.doesNotMatch(
    JSON.stringify(
      renderedDrawer?.queryClient
        .getQueryCache()
        .getAll()
        .map((query) => query.state.data)
    ),
    /one-time-test-secret/
  )
  await act(async () => findButton('I saved the key, close', true).click())
  assert.equal(document.querySelector('input[aria-label="API Key"]'), null)
})

test('an ambiguous creation failure cannot silently create a second key', async () => {
  const payloads: Array<Record<string, unknown>> = []
  installApiFixtures(payloads)
  apiClient.post = async (_url, data) => {
    payloads.push(data as Record<string, unknown>)
    throw new Error('connection lost')
  }
  await renderCreateDrawer()
  await selectComboboxOption(
    getControlByLabel<HTMLButtonElement>('Group'),
    'Standard access'
  )
  await changeInput(getControlByLabel<HTMLInputElement>('Name'), 'First device')
  await act(async () => findButton('Create API Key', true).click())
  await act(async () =>
    waitForCondition(
      () => !!document.querySelector('[role="alert"]'),
      'uncertain creation message missing'
    )
  )
  assert.equal(findButton('Create API Key', true).disabled, true)
  assert.equal(payloads.length, 1)
})

test('a limited key uses a fixed Credit basis after changing the display currency', async () => {
  useSystemConfigStore.getState().setConfig({
    currency: {
      ...DEFAULT_CURRENCY_CONFIG,
      currencyUnit: 'credit',
      creditsPerUsd: 500000,
      creditsPerUsdExact: '500000',
      cnyPerUsd: 7.2,
      cnyPerUsdExact: '7.2',
      legacyPricingUnitsPerUsd: 1,
    },
  })
  const previousUser = useAuthStore.getState().auth.user
  const { setUser } = useAuthStore.getState().auth
  setUser({
    id: 201,
    username: 'key-owner',
    role: 1,
    setting: JSON.stringify({ wallet_display_currency: 'USD', language: 'en' }),
  })
  try {
    const created: Array<Record<string, unknown>> = []
    installApiFixtures(created)
    await renderCreateDrawer()
    await selectComboboxOption(
      getControlByLabel<HTMLButtonElement>('Group'),
      'Standard access'
    )
    await changeInput(getControlByLabel<HTMLInputElement>('Name'), 'fixed')
    await act(async () =>
      getControlByLabel<HTMLButtonElement>('Unlimited Quota').click()
    )
    await changeInput(
      getControlByLabel<HTMLInputElement>('Quota (USD)'),
      '1.25'
    )
    await act(async () => {
      const { user } = useAuthStore.getState().auth
      assert.ok(user)
      setUser({
        ...user,
        setting: JSON.stringify({
          ...parseWalletCurrencySettings(user.setting),
          wallet_display_currency: 'CNY',
        }),
      })
    })
    assert.equal(getControlByLabel<HTMLInputElement>('Quota (CNY)').value, '9')
    await act(async () => findButton('Create API Key', true).click())
    await act(async () =>
      waitForCondition(() => created.length === 1, 'limited key not submitted')
    )
    assert.equal(created[0]?.remain_quota, 625000)
    assert.equal(created[0]?.unlimited_quota, false)
  } finally {
    await act(async () => setUser(previousUser))
  }
})

test('a server exposing only neutral Auto creates a key without cross-group retry', async () => {
  const payloads: Array<Record<string, unknown>> = []
  installApiFixtures(payloads)
  const fixtureGet = apiClient.get
  const groups = {
    success: true,
    data: { auto: { desc: 'Automatic routing', ratio: 'model-specific' } },
  }
  const order = { success: true, data: { groups: ['auto'], max_count: 16 } }
  apiClient.get = async (url) =>
    url === '/api/user/self/groups'
      ? { data: groups }
      : url === '/api/token/auto-groups'
        ? { data: order }
        : fixtureGet(url)
  await renderCreateDrawer()
  assert.ok(renderedDrawer)
  await act(async () => {
    renderedDrawer?.queryClient.setQueryData(['user-groups'], groups)
    renderedDrawer?.queryClient.setQueryData(['token-auto-groups'], order)
  })
  await selectComboboxOption(
    getControlByLabel<HTMLButtonElement>('Group'),
    'Automatic routing'
  )
  const retry = getControlByLabel<HTMLInputElement>('Cross-group retry')
  assert.equal(retry.disabled, true)
  assert.equal(retry.checked, false)
  await changeInput(
    getControlByLabel<HTMLInputElement>('Name'),
    'Single group device'
  )
  await act(async () => findButton('Create API Key', true).click())
  await act(async () =>
    waitForCondition(
      () => payloads.length === 1,
      'neutral Auto key was not submitted'
    )
  )
  assert.equal(payloads[0]?.group, 'auto')
  assert.deepEqual(payloads[0]?.auto_groups, [])
  assert.equal(payloads[0]?.cross_group_retry, false)
})

test('editing a neutral Auto token preserves normal metadata and submits an inherited empty override', async () => {
  const payloads: Array<Record<string, unknown>> = []
  installApiFixtures(payloads)
  const fixtureGet = apiClient.get
  const token: ApiKey = {
    id: 20,
    name: 'Single group device',
    key: '',
    status: 1,
    remain_quota: 0,
    used_quota: 0,
    unlimited_quota: true,
    expired_time: -1,
    created_time: 1,
    accessed_time: 1,
    group: 'auto',
    auto_groups: ['auto'],
    cross_group_retry: false,
    model_limits_enabled: false,
    model_limits: '',
    allow_ips: '',
  }
  const groups = {
    success: true,
    data: { auto: { desc: 'Automatic routing', ratio: 'model-specific' } },
  }
  const order = { success: true, data: { groups: ['auto'], max_count: 16 } }
  apiClient.get = async (url) =>
    url === '/api/user/self/groups'
      ? { data: groups }
      : url === '/api/token/auto-groups'
        ? { data: order }
        : url === '/api/token/20'
          ? { data: { success: true, data: token } }
          : fixtureGet(url)
  apiClient.put = async (url, data) => {
    assert.equal(url, '/api/token/')
    payloads.push(data as Record<string, unknown>)
    return { data: { success: true } }
  }
  await renderCreateDrawer(token, true)
  assert.ok(renderedDrawer)
  await act(async () => {
    renderedDrawer?.queryClient.setQueryData(['user-groups'], groups)
    renderedDrawer?.queryClient.setQueryData(['token-auto-groups'], order)
  })
  assert.equal(
    document.body.textContent?.includes('No valid custom Auto groups remain'),
    false
  )
  await changeInput(
    getControlByLabel<HTMLInputElement>('Name'),
    'Renamed neutral device'
  )
  await act(async () => findButton('Save changes', true).click())
  await act(async () =>
    waitForCondition(
      () => payloads.length === 1,
      'neutral Auto update not submitted'
    )
  )
  assert.equal(payloads[0]?.id, 20)
  assert.equal(payloads[0]?.name, 'Renamed neutral device')
  assert.equal(payloads[0]?.group, 'auto')
  assert.deepEqual(payloads[0]?.auto_groups, [])
  assert.equal(payloads[0]?.cross_group_retry, false)
})

for (const retry of [false, true]) {
  test(`editing an existing Auto key preserves routing and retry=${retry} while the group catalogue omits Auto`, async () => {
    const payloads: Array<Record<string, unknown>> = []
    installApiFixtures([])
    const fixtureGet = apiClient.get
    const token: ApiKey = {
      id: 42,
      name: 'Existing Auto',
      key: 'sk-masked',
      status: 1,
      remain_quota: 0,
      used_quota: 0,
      unlimited_quota: true,
      expired_time: -1,
      created_time: 1,
      accessed_time: 1,
      group: 'auto',
      auto_groups: ['vip', 'default'],
      cross_group_retry: retry,
      model_limits_enabled: false,
      model_limits: '',
      allow_ips: '',
    }
    const missingAuto = { default: { desc: 'Standard access', ratio: 1 } }
    apiClient.get = async (url) =>
      url === '/api/user/self/groups'
        ? { data: { success: true, data: missingAuto } }
        : url === '/api/token/42'
          ? { data: { success: true, data: token } }
          : fixtureGet(url)
    apiClient.put = async (url, data) => {
      assert.equal(url, '/api/token/')
      payloads.push(data as Record<string, unknown>)
      return { data: { success: true } }
    }
    await renderCreateDrawer(token, false, missingAuto)
    await changeInput(
      getControlByLabel<HTMLInputElement>('Name'),
      'Only renamed'
    )
    await act(async () => findButton('Save changes', true).click())
    await act(async () =>
      waitForCondition(() => payloads.length === 1, 'rename was not submitted')
    )
    assert.equal(payloads[0]?.group, 'auto')
    assert.deepEqual(payloads[0]?.auto_groups, ['vip', 'default'])
    assert.equal(payloads[0]?.cross_group_retry, retry)
    assert.equal(payloads[0]?.name, 'Only renamed')
  })
}
