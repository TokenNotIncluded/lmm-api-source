/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { after, afterEach, beforeEach, test } from 'node:test'

import { Window } from 'happy-dom'

const unexpected: string[] = []
const rejectNetwork = ({ request }: { request: { url: string } }): never => {
  unexpected.push(request.url)
  throw new Error(`Unexpected network: ${request.url}`)
}
const dom = new Window({
  url: 'https://console.example.test/system-settings/security',
  settings: {
    fetch: {
      interceptor: {
        beforeAsyncRequest: async (context) => rejectNetwork(context),
        beforeSyncRequest: rejectNetwork,
      },
    },
  },
})
dom.document.write('<!doctype html><html><head></head><body></body></html>')
const globals = new Map<string, PropertyDescriptor | undefined>()
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'HTMLInputElement',
  'HTMLTextAreaElement',
  'HTMLButtonElement',
  'SVGElement',
  'Node',
  'NodeFilter',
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
  'localStorage',
  'sessionStorage',
  'matchMedia',
  'customElements',
] as const) {
  globals.set(key, Object.getOwnPropertyDescriptor(globalThis, key))
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: dom[key],
  })
}
globals.set(
  'IS_REACT_ACT_ENVIRONMENT',
  Object.getOwnPropertyDescriptor(globalThis, 'IS_REACT_ACT_ENVIRONMENT')
)
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })

const React = await import('react')
const { act } = React
const { createRoot } = await import('react-dom/client')
const { QueryClient, QueryClientProvider, notifyManager } =
  await import('@tanstack/react-query')
const { default: i18n } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const { installSupportedAuthBrowser } =
  await import('@/test-support/supported-auth-browser')
const { SettingsPageProvider } =
  await import('../components/settings-page-context')
const { getOptionValue, useSystemOptions } =
  await import('../hooks/use-system-options')
const { AntiRelaySection } = await import('./anti-relay-section')
const { toast } = await import('sonner')
installSupportedAuthBrowser()
await i18n.use(initReactI18next).init({
  lng: 'en',
  fallbackLng: 'en',
  resources: { en: { translation: {} } },
})

const messages: { kind: string; message: string }[] = []
const originalToasts = new Map(
  ['error', 'success', 'warning', 'info'].map((kind) => [
    kind,
    Reflect.get(toast, kind),
  ])
)
for (const kind of ['error', 'success', 'warning', 'info'] as const) {
  Reflect.set(toast, kind, (message: unknown) => {
    messages.push({ kind, message: String(message) })
    return 0
  })
}
const defaults = {
  AntiRelayEnabled: false,
  AntiRelayRejectProxyHeadersEnabled: false,
  AntiRelayHTTPSOnlyEnabled: true,
  AntiRelayBlockedCIDRs: ['198.51.100.1'],
  AntiRelayTrustedProxyCIDRs: ['127.0.0.1'],
}
type Request = { method: string; path: string; body: Record<string, unknown> }
let server: Record<string, string>
let requests: Request[]
let capabilities: { read_only: boolean; writable_keys: string[] } | undefined
let transport: (request: Request) => Promise<unknown>
const originalAdapter = api.defaults.adapter
function optionsResponse() {
  return {
    success: true,
    message: '',
    data: Object.entries(server).map(([key, value]) => ({ key, value })),
    ...(capabilities ? { capabilities } : {}),
  }
}
const writes = () => requests.filter(({ method }) => method !== 'get')
const optionReads = () =>
  requests.filter(
    ({ method, path }) => method === 'get' && path === '/api/option/'
  )
function deferred() {
  let resolve!: () => void
  const promise = new Promise<void>((done) => {
    resolve = done
  })
  return { promise, resolve }
}
async function flush() {
  await act(
    async () => new Promise<void>((resolve) => notifyManager.schedule(resolve))
  )
}
async function until(check: () => boolean, description: string) {
  for (let i = 0; i < 100 && !check(); i++) await flush()
  assert.ok(
    check(),
    `${description}; writes=${JSON.stringify(writes())}; messages=${JSON.stringify(messages)}`
  )
}
function Settings() {
  const options = useSystemOptions()
  return options.data ? (
    <AntiRelaySection
      defaultValues={getOptionValue(options.data.data, defaults)}
    />
  ) : (
    <p>Loading settings</p>
  )
}
const mounts: {
  root: ReturnType<typeof createRoot>
  client: InstanceType<typeof QueryClient>
}[] = []
async function mount() {
  const host = document.createElement('div')
  const actions = document.createElement('div')
  document.body.append(host, actions)
  const root = createRoot(host)
  const client = new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: Infinity },
      mutations: { retry: false },
    },
  })
  mounts.push({ root, client })
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <I18nextProvider i18n={i18n}>
          <SettingsPageProvider actionsContainer={actions}>
            <Settings />
          </SettingsPageProvider>
        </I18nextProvider>
      </QueryClientProvider>
    )
  )
  await until(
    () => Boolean(host.querySelector('textarea')),
    'initial settings loaded'
  )
  return { host, actions, client }
}
function blocked() {
  const field = document.querySelector<HTMLTextAreaElement>(
    'textarea[name="AntiRelayBlockedCIDRs"]'
  )
  assert.ok(field)
  return field
}
function enabled() {
  const control = document.querySelector<HTMLButtonElement>('[role="switch"]')
  assert.ok(control)
  return control
}
function saveButton(actions: HTMLElement) {
  const button = [
    ...actions.querySelectorAll<HTMLButtonElement>('button'),
  ].find((candidate) =>
    ['Save anti-relay settings', 'Saving...'].includes(
      candidate.textContent?.trim() ?? ''
    )
  )
  assert.ok(button)
  return button
}
async function click(element: HTMLElement) {
  await act(async () => element.click())
  await flush()
}
async function edit(value: string) {
  const field = blocked()
  const setter = Object.getOwnPropertyDescriptor(
    dom.HTMLTextAreaElement.prototype,
    'value'
  )?.set
  assert.ok(setter)
  await act(async () => {
    setter.call(field, value)
    field.dispatchEvent(new Event('input', { bubbles: true }))
  })
  await flush()
}
async function changeTwoFields(actions: HTMLElement) {
  await edit('203.0.113.8')
  await click(enabled())
  await click(saveButton(actions))
}
function isSaved(host: HTMLElement) {
  return host.textContent?.includes('Anti-relay settings saved') === true
}
function isFailed(host: HTMLElement) {
  return (
    host.textContent?.includes('Anti-relay settings could not be saved') ===
    true
  )
}

beforeEach(() => {
  useAuthStore.getState().auth.setBundle({
    access_token: 'synthetic-anti-relay-owner',
    token_type: 'Bearer',
    access_expires_at: 2000000000,
    user: { id: 41, username: 'synthetic-owner', role: 100 },
    session: {
      sid: 'synthetic-session',
      current: true,
      login_method: 'password',
      ip: '',
      user_agent: '',
      created_at: 1,
      last_active_at: 1,
      expires_at: 2000000000,
    },
  })
  server = Object.fromEntries(
    Object.entries(defaults).map(([key, value]) => [
      key,
      Array.isArray(value) ? JSON.stringify(value) : String(value),
    ])
  )
  requests = []
  capabilities = undefined // Existing full-options compatibility contract only.
  transport = async ({ method, path, body }) => {
    if (method === 'get' && path === '/api/option/') return optionsResponse()
    if (method === 'put' && path === '/api/option/') {
      server[String(body.key)] = String(body.value)
      return { success: true, message: '' }
    }
    unexpected.push(`${method} ${path}`)
    throw new Error('Unexpected settings request')
  }
  api.defaults.adapter = async (config) => {
    const request = {
      method: config.method ?? '',
      path: config.url ?? '',
      body:
        typeof config.data === 'string'
          ? JSON.parse(config.data)
          : (config.data ?? {}),
    }
    requests.push(request)
    try {
      return {
        config,
        data: await transport(request),
        status: 200,
        statusText: 'fixture',
        headers: {},
      }
    } catch (error) {
      throw Object.assign(
        error instanceof Error ? error : new Error(String(error)),
        { config }
      )
    }
  }
})
afterEach(async () => {
  for (const { root, client } of mounts.splice(0)) {
    await act(async () => root.unmount())
    client.clear()
  }
  api.defaults.adapter = originalAdapter
  document.body.replaceChildren()
  messages.splice(0)
  assert.deepEqual(unexpected.splice(0), [])
})
after(() => {
  for (const [kind, value] of originalToasts) Reflect.set(toast, kind, value)
  dom.close()
  for (const [key, value] of globals) {
    if (value) Object.defineProperty(globalThis, key, value)
    else Reflect.deleteProperty(globalThis, key)
  }
})

test('real anti-relay save waits for its slow refresh and enables only after the list is acknowledged', async () => {
  const gate = deferred()
  const base = transport
  transport = async (request) => {
    if (request.method === 'get' && writes().length === 1) await gate.promise
    return base(request)
  }
  const ui = await mount()
  try {
    await changeTwoFields(ui.actions)
    await until(
      () => optionReads().length === 2,
      'first acknowledged write starts its refresh'
    )
    assert.equal(
      saveButton(ui.actions).disabled,
      true,
      'the sequence remains pending during the read'
    )
    assert.equal(isFailed(ui.host), false)
    assert.deepEqual(
      writes().map(({ body }) => body.key),
      ['AntiRelayBlockedCIDRs']
    )
    const form = ui.host.querySelector('form')
    assert.ok(form)
    await act(async () => {
      form.dispatchEvent(
        new Event('submit', { bubbles: true, cancelable: true })
      )
    })
    await flush()
    assert.equal(
      writes().length,
      1,
      'a second submit event cannot overlap the pending sequence'
    )
    await act(async () => gate.resolve())
    await until(() => isSaved(ui.host), 'both ordered writes finish')
    assert.deepEqual(
      writes().map(({ body }) => body),
      [
        { key: 'AntiRelayBlockedCIDRs', value: '["203.0.113.8"]' },
        { key: 'AntiRelayEnabled', value: true },
      ]
    )
    assert.equal(
      optionReads().length,
      3,
      'each write has one refresh without duplicate reads'
    )
    assert.equal(
      messages.filter(({ kind }) => kind === 'error' || kind === 'warning')
        .length,
      0
    )
  } finally {
    await act(async () => gate.resolve())
  }
})

test('real anti-relay disable is acknowledged and refreshed before changing lists', async () => {
  server.AntiRelayEnabled = 'true'
  const ui = await mount()
  await changeTwoFields(ui.actions)
  await until(() => isSaved(ui.host), 'disabled policy and list are saved')
  assert.deepEqual(
    writes().map(({ body }) => body.key),
    ['AntiRelayEnabled', 'AntiRelayBlockedCIDRs']
  )
  assert.equal(server.AntiRelayEnabled, 'false')
})

test('failed refresh stops after the acknowledged write, preserves the draft and never replays that write', async () => {
  const base = transport
  let failRead = true
  transport = async (request) => {
    if (request.method === 'get' && writes().length > 0 && failRead) {
      throw new Error('refresh unavailable')
    }
    return base(request)
  }
  const ui = await mount()
  await changeTwoFields(ui.actions)
  await until(
    () => isFailed(ui.host) && messages.some(({ kind }) => kind === 'warning'),
    'refresh failure stops the sequence'
  )
  assert.deepEqual(
    writes().map(({ body }) => body.key),
    ['AntiRelayBlockedCIDRs']
  )
  assert.equal(blocked().value, '203.0.113.8')
  assert.equal(enabled().getAttribute('aria-checked'), 'true')
  assert.equal(isSaved(ui.host), false)
  assert.equal(messages.filter(({ kind }) => kind === 'warning').length, 1)
  assert.equal(messages.filter(({ kind }) => kind === 'error').length, 0)
  await flush()
  assert.equal(writes().length, 1, 'there is no automatic write retry')
  failRead = false
  await act(async () =>
    ui.client.refetchQueries({ queryKey: ['system-options'] })
  )
  await flush()
  await click(saveButton(ui.actions))
  await until(
    () => isSaved(ui.host),
    'explicit retry saves only the remaining field'
  )
  assert.deepEqual(
    writes().map(({ body }) => body.key),
    ['AntiRelayBlockedCIDRs', 'AntiRelayEnabled']
  )
})

test('a rejected second PUT retains its draft and explicit retry does not replay the first PUT', async () => {
  const base = transport
  let rejectEnable = true
  transport = async (request) =>
    request.method === 'put' &&
    request.body.key === 'AntiRelayEnabled' &&
    rejectEnable
      ? { success: false, message: 'policy enable rejected' }
      : base(request)
  const ui = await mount()
  await changeTwoFields(ui.actions)
  await until(() => isFailed(ui.host), 'the second write rejection is visible')
  assert.deepEqual(
    writes().map(({ body }) => body.key),
    ['AntiRelayBlockedCIDRs', 'AntiRelayEnabled']
  )
  assert.equal(blocked().value, '203.0.113.8')
  assert.equal(enabled().getAttribute('aria-checked'), 'true')
  assert.equal(isSaved(ui.host), false)
  assert.deepEqual(
    messages
      .filter(({ kind }) => kind === 'error')
      .map(({ message }) => message),
    ['policy enable rejected']
  )
  assert.equal(
    optionReads().length,
    2,
    'a rejected write does not start a success refresh'
  )
  rejectEnable = false
  await click(saveButton(ui.actions))
  await until(() => isSaved(ui.host), 'retry acknowledges the remaining field')
  assert.deepEqual(
    writes().map(({ body }) => body.key),
    ['AntiRelayBlockedCIDRs', 'AntiRelayEnabled', 'AntiRelayEnabled']
  )
})

test('refreshed capability withdrawal blocks the next PUT without broadening native writable keys', async () => {
  const base = transport
  transport = async (request) => {
    if (request.method === 'get' && writes().length > 0) {
      capabilities = { read_only: true, writable_keys: [] }
    }
    return base(request)
  }
  const ui = await mount()
  await changeTwoFields(ui.actions)
  await until(() => isFailed(ui.host), 'permission withdrawal is visible')
  assert.deepEqual(
    writes().map(({ body }) => body.key),
    ['AntiRelayBlockedCIDRs']
  )
  assert.equal(enabled().getAttribute('aria-checked'), 'true')
  assert.equal(isSaved(ui.host), false)
  assert.deepEqual(
    messages
      .filter(({ kind }) => kind === 'error')
      .map(({ message }) => message),
    ['Read only']
  )
})

test('edits during the inter-step refresh survive the accepted sequence', async () => {
  const gate = deferred()
  const base = transport
  transport = async (request) => {
    if (request.method === 'get' && writes().length === 1) await gate.promise
    return base(request)
  }
  const ui = await mount()
  try {
    await changeTwoFields(ui.actions)
    await until(() => optionReads().length === 2, 'refresh is pending')
    await edit('203.0.113.99')
    await act(async () => gate.resolve())
    await until(
      () => writes().length === 2 && !saveButton(ui.actions).disabled,
      'submitted sequence completes'
    )
    assert.equal(blocked().value, '203.0.113.99')
    assert.equal(isSaved(ui.host), false, 'later input remains unsaved')
    await click(saveButton(ui.actions))
    await until(() => isSaved(ui.host), 'later edit is explicitly saved')
    assert.deepEqual(
      writes().map(({ body }) => body),
      [
        { key: 'AntiRelayBlockedCIDRs', value: '["203.0.113.8"]' },
        { key: 'AntiRelayEnabled', value: true },
        { key: 'AntiRelayBlockedCIDRs', value: '["203.0.113.99"]' },
      ]
    )
  } finally {
    await act(async () => gate.resolve())
  }
})

test('a sole acknowledged write stays saved when its refresh fails and is not replayed', async () => {
  const base = transport
  transport = async (request) => {
    if (request.method === 'get' && writes().length > 0) {
      throw new Error('sole write refresh unavailable')
    }
    return base(request)
  }
  const ui = await mount()
  await edit('203.0.113.8')
  await click(saveButton(ui.actions))
  await until(
    () =>
      !saveButton(ui.actions).disabled &&
      messages.some(({ kind }) => kind === 'warning'),
    'the accepted single write settles despite its failed read'
  )
  assert.equal(isFailed(ui.host), false)
  assert.equal(
    isSaved(ui.host),
    true,
    'the accepted value becomes the clean form baseline'
  )
  assert.equal(blocked().value, '203.0.113.8')
  assert.deepEqual(
    writes().map(({ body }) => body),
    [{ key: 'AntiRelayBlockedCIDRs', value: '["203.0.113.8"]' }]
  )
  assert.equal(messages.filter(({ kind }) => kind === 'warning').length, 1)
  assert.equal(messages.filter(({ kind }) => kind === 'error').length, 0)
  await click(saveButton(ui.actions))
  await until(
    () =>
      messages.some(
        ({ kind, message }) =>
          kind === 'info' && message === 'No changes to save'
      ),
    'an unchanged form does not submit the accepted value again'
  )
  assert.equal(writes().length, 1)
  assert.equal(optionReads().length, 2)
  assert.equal(isFailed(ui.host), false)
  assert.equal(isSaved(ui.host), true)
})

test('a failed refresh after the last ACK preserves later edits without replaying earlier writes', async () => {
  const gate = deferred()
  const base = transport
  let failFinalRead = true
  transport = async (request) => {
    if (request.method === 'get' && writes().length === 2 && failFinalRead) {
      await gate.promise
      throw new Error('last write refresh unavailable')
    }
    return base(request)
  }
  const ui = await mount()
  try {
    await changeTwoFields(ui.actions)
    await until(
      () =>
        optionReads().length === 3 &&
        ui.client.getQueryState(['system-options'])?.fetchStatus === 'fetching',
      'the final acknowledged write starts its read'
    )
    await flush()
    assert.equal(writes().length, 2)
    await until(
      () => saveButton(ui.actions).disabled,
      'the last acknowledged write keeps its save action pending until readback settles'
    )
    await edit('203.0.113.99')
    await act(async () => gate.resolve())
    await until(
      () =>
        !saveButton(ui.actions).disabled &&
        messages.some(({ kind }) => kind === 'warning'),
      'all submitted writes settle despite the last read failure'
    )
    assert.equal(isFailed(ui.host), false)
    assert.equal(
      isSaved(ui.host),
      false,
      'a later edit is still an unsaved draft'
    )
    assert.equal(blocked().value, '203.0.113.99')
    assert.equal(enabled().getAttribute('aria-checked'), 'true')
    assert.equal(messages.filter(({ kind }) => kind === 'warning').length, 1)
    assert.equal(messages.filter(({ kind }) => kind === 'error').length, 0)
    await flush()
    assert.equal(
      writes().length,
      2,
      'neither an acknowledged value nor a new draft is written automatically'
    )
    failFinalRead = false
    await act(async () =>
      ui.client.refetchQueries({ queryKey: ['system-options'] })
    )
    await flush()
    assert.equal(blocked().value, '203.0.113.99')
    await click(saveButton(ui.actions))
    await until(
      () => isSaved(ui.host),
      'the later draft is explicitly saved after refreshing'
    )
    assert.deepEqual(
      writes().map(({ body }) => body),
      [
        { key: 'AntiRelayBlockedCIDRs', value: '["203.0.113.8"]' },
        { key: 'AntiRelayEnabled', value: true },
        { key: 'AntiRelayBlockedCIDRs', value: '["203.0.113.99"]' },
      ]
    )
  } finally {
    await act(async () => gate.resolve())
  }
})
