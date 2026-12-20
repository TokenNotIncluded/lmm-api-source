/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
// @ts-expect-error Bun's test module is available only in the test runtime.
import { mock as moduleMock } from 'bun:test'
import assert from 'node:assert/strict'
import { after, afterEach, test } from 'node:test'

import { Window } from 'happy-dom'
import type { ReactNode } from 'react'

import type { NativeConfiguration } from '@/features/channels/native-api'

const dom = new Window()
for (const [name, value] of Object.entries({
  window: dom,
  document: dom.document,
  navigator: dom.navigator,
  HTMLElement: dom.HTMLElement,
  Element: dom.Element,
  Node: dom.Node,
  Event: dom.Event,
  MouseEvent: dom.MouseEvent,
  MutationObserver: dom.MutationObserver,
  ResizeObserver: dom.ResizeObserver,
  HTMLInputElement: dom.HTMLInputElement,
  HTMLButtonElement: dom.HTMLButtonElement,
  DocumentFragment: dom.DocumentFragment,
  ShadowRoot: dom.ShadowRoot,
  requestAnimationFrame: dom.requestAnimationFrame.bind(dom),
  cancelAnimationFrame: dom.cancelAnimationFrame.bind(dom),
  getComputedStyle: dom.getComputedStyle.bind(dom),
})) {
  Object.defineProperty(globalThis, name, { configurable: true, value })
}
Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', {
  configurable: true,
  value: true,
})

let section = 'model-pricing'
const router = await import('@tanstack/react-router')
moduleMock.module('@tanstack/react-router', () => ({
  ...router,
  useParams: () => ({ section }),
}))
moduleMock.module('../components/settings-page', () => ({
  SettingsPage: () => {
    throw new Error(
      'Native prices must not use the partial legacy options view'
    )
  },
  SettingsPageFrame: ({ children }: { children: ReactNode }) => children,
}))
const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { QueryClient, QueryClientProvider, notifyManager } =
  await import('@tanstack/react-query')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const { NativePricingSection } = await import('./native-pricing-section')
notifyManager.setScheduler(queueMicrotask)
const i18n = createInstance()
await i18n
  .use(initReactI18next)
  .init({ lng: 'en', resources: { en: { translation: {} } } })
const previous = useAuthStore.getState().auth
const adapter = api.defaults.adapter
let dispose: (() => Promise<void>) | undefined
afterEach(async () => {
  await dispose?.()
  dispose = undefined
  api.defaults.adapter = adapter
  useAuthStore.setState({ auth: previous })
  document.body.replaceChildren()
})
after(() => dom.close())

function configuration(): NativeConfiguration {
  const config: NativeConfiguration = {
    version: { routing: 3, pricing: 2 },
    secret_storage_enabled: false,
    routing: {
      version: 3,
      upstreams: [
        {
          id: 3,
          endpoint: 'https://supplier.example/v1',
          credential: { id: 9, revision: 1 },
          protocol: 'deepseek_search',
          enabled: true,
        },
      ],
      groups: [{ name: 'default', enabled: true }],
      aliases: [],
      routes: [
        {
          id: 7,
          model: 'deepseek-search',
          group: 'default',
          enabled: true,
          speeds: ['standard'],
          targets: [
            {
              id: 5,
              upstream_id: 3,
              upstream_model: 'deepseek-search',
              enabled: true,
              priority: 0,
              weight: 1,
              speeds: ['standard'],
              payload: 'exact',
              timeout_ms: 30000,
            },
          ],
          failover: {
            max_attempts: 1,
            retry_on: [],
            allow_replay_after_send: false,
          },
        },
      ],
    },
    prices: {
      version: 2,
      rules: [
        {
          id: 19,
          model: 'imported-model',
          group: 'default',
          speed: 'standard',
          rates: {
            input: 2000000,
            output: 6000000,
            cache_read: 500000,
            cache_write: 0,
            request: 0,
          },
          group_multiplier_ppm: 750000,
          speed_multiplier_ppm: 1000000,
        },
      ],
    },
    bindings: {
      names: {},
      contexts: [],
      vendors: {},
      models: {},
      discoveries: {},
      price_drafts: {},
    },
  }
  const source = config.routing.routes[0]
  config.routing.upstreams.push({
    ...config.routing.upstreams[0],
    id: 9,
    protocol: 'openai_chat',
    endpoint: 'http://127.0.0.1:17112',
  })
  for (const [index, model] of [
    'imported-model',
    'imported-model-copy',
    'openrouter/auto-beta',
  ].entries()) {
    config.routing.routes.push({
      ...source,
      id: 20 + index,
      model,
      targets: [
        {
          ...source.targets[0],
          id: 50 + index,
          upstream_id: 9,
          upstream_model: model,
        },
      ],
    })
  }
  return config
}
async function mount(
  nativeConfiguration = true,
  role = 100,
  rejectRequirement = false,
  prepare?: (current: ReturnType<typeof configuration>) => void
) {
  useAuthStore.getState().auth.setBundle({
    access_token: 'synthetic-pricing-session',
    token_type: 'Bearer',
    access_expires_at: 2_000_000_000,
    user: { id: 501, role, username: 'synthetic-admin' },
    session: {
      sid: 'synthetic-pricing-sid',
      current: true,
      login_method: 'password',
      ip: '127.0.0.1',
      user_agent: 'synthetic',
      created_at: 1,
      last_active_at: 1,
      expires_at: 2_000_000_000,
    },
  })
  const requests: string[] = []
  const writes: Array<{ path: string; body: Record<string, unknown> }> = []
  let current = configuration()
  const labels: Record<string, string> = {}
  const multipliers: Record<string, number> = {}
  prepare?.(current)
  api.defaults.adapter = async (config) => {
    requests.push(config.url ?? '')
    if (config.method !== 'get') {
      const body =
        typeof config.data === 'string' ? JSON.parse(config.data) : config.data
      writes.push({ path: config.url ?? '', body })
      assert.deepEqual(body.expected_version, current.version)
      let data: unknown
      if (config.url === '/core/v1/admin/routing/groups/preview') {
        assert.equal(config.method, 'post')
        data = {
          saved: false,
          expected_version: current.version,
          confirmation_digest: 'b'.repeat(64),
        }
      } else if (config.url === '/core/v1/admin/routing/groups') {
        assert.equal(config.method, 'put')
        assert.equal(body.confirmation_digest, 'b'.repeat(64))
        const { operation, group, display_name, multiplier_ppm, enabled } =
          body.change
        let groups = current.routing.groups
        if (operation === 'create') {
          groups = [...groups, { name: group, enabled: true }]
          multipliers[group] = multiplier_ppm
        } else if (operation === 'rename') {
          labels[group] = display_name
        } else if (operation === 'set_enabled') {
          groups = groups.map((item) =>
            item.name === group ? { ...item, enabled } : item
          )
        } else if (operation === 'delete') {
          groups = groups.filter(({ name }) => name !== group)
          delete labels[group]
          delete multipliers[group]
        } else assert.fail(`Unexpected group operation: ${operation}`)
        const version = {
          routing: current.version.routing + 1,
          pricing:
            current.version.pricing +
            (operation === 'create' || operation === 'delete' ? 1 : 0),
        }
        const bindings = {
          ...current.bindings,
          group_labels: { ...labels },
          official_prices: {
            models: {},
            group_multipliers_ppm: { ...multipliers },
            speed_multipliers_ppm: { fast: 1000000, ultrafast: 1000000 },
          },
        }
        current = {
          ...current,
          version,
          routing: { ...current.routing, groups, version: version.routing },
          prices: { ...current.prices, version: version.pricing },
          bindings,
        }
        data = { version }
      } else if (
        config.url === '/core/v1/admin/routing/configuration/preview'
      ) {
        assert.equal(config.method, 'post')
        if (
          rejectRequirement &&
          body.bindings.official_prices.require_verified
        ) {
          throw Object.assign(new Error('Official pricing is incomplete'), {
            isAxiosError: true,
            response: {
              data: {
                code: 'OFFICIAL_PRICING_INCOMPLETE',
                data: { models: ['deepseek-search'], groups: ['default'] },
              },
            },
          })
        }
        data = { ...body, saved: false, confirmation_digest: 'c'.repeat(64) }
      } else if (config.url === '/core/v1/admin/routing/configuration') {
        assert.equal(config.method, 'put')
        assert.equal(body.confirmation_digest, 'c'.repeat(64))
        const version = {
          routing: body.routing.version,
          pricing: body.prices.version,
        }
        current = {
          ...current,
          version,
          routing: body.routing,
          prices: body.prices,
          bindings: body.bindings,
        }
        data = { version }
      } else if (config.url === '/core/v1/admin/routing/prices/preview') {
        assert.equal(config.method, 'post')
        data = {
          confirmation_digest: 'a'.repeat(64),
          before: current.prices,
          after: body.prices,
        }
      } else if (config.url === '/core/v1/admin/routing/prices') {
        assert.equal(config.method, 'put')
        assert.equal(body.confirmation_digest, 'a'.repeat(64))
        current = {
          ...current,
          version: { routing: 4, pricing: 3 },
          routing: { ...current.routing, version: 4 },
          prices: body.prices,
        }
        data = { version: current.version }
      } else assert.fail(`Unexpected write: ${config.url}`)
      return {
        config,
        headers: {},
        status: 200,
        statusText: 'OK',
        data: { success: true, data },
      }
    }
    const data =
      config.url === '/api/channel/ops'
        ? { native_configuration: nativeConfiguration, native_secrets: false }
        : config.url === '/core/v1/admin/routing/configuration'
          ? current
          : config.url === '/core/v1/admin/routing/pricing-source-snapshot'
            ? {
                contract: 'core.legacy-pricing-snapshot.v1',
                purpose: 'reference_only',
                source_sha256: 'b'.repeat(64),
                observed_at: 1700000000,
                options: [
                  {
                    key: 'UserUsableGroups',
                    value: '{"default":"Original description"}',
                  },
                ],
                enabled_channels: [],
                unsupported: [],
              }
            : assert.fail(`Unexpected request: ${config.url}`)
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: { success: true, data },
    }
  }
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  const container = document.createElement('div')
  document.body.append(container)
  const root = createRoot(container)
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <I18nextProvider i18n={i18n}>
          <NativePricingSection groupWorkspace={section === 'group-pricing'} />
        </I18nextProvider>
      </QueryClientProvider>
    )
  )
  dispose = async () => {
    await act(async () => root.unmount())
    client.clear()
  }
  return { container, requests, writes }
}
async function until(check: () => boolean) {
  for (let attempt = 0; attempt < 100 && !check(); attempt++) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 10))
    })
  }
  assert.ok(check(), 'Native pricing did not reach the expected state')
}
test('group pricing shows one group row with old description and editable multiplier', async () => {
  section = 'group-pricing'
  const { container, requests, writes } = await mount()
  await until(
    () => container.textContent?.includes('Original description') === true
  )
  const row = container.querySelector('tbody tr')
  assert.ok(row)
  assert.match(row.textContent ?? '', /default.*Original description/)
  assert.doesNotMatch(
    container.textContent ?? '',
    /Original configuration|Official base price/
  )
  assert.doesNotMatch(
    container.querySelector('table')?.textContent ?? '',
    /imported-model/
  )
  assert.equal(container.querySelector('[role="tab"]'), null)
  const field = row.querySelector<HTMLInputElement>(
    'input[inputmode="decimal"]'
  )
  assert.ok(field)
  assert.equal(field.value, '0.75')
  assert.ok(row.querySelector('button[aria-label="Delete group · default"]'))
  const confirm = () =>
    Array.from(row.querySelectorAll('button')).find(
      ({ textContent }) => textContent === 'Confirm'
    )
  assert.equal(confirm(), undefined)
  const setValue = Object.getOwnPropertyDescriptor(
    dom.HTMLInputElement.prototype,
    'value'
  )?.set
  assert.ok(setValue)
  await act(async () => {
    setValue.call(field, '1.25')
    field.dispatchEvent(new Event('input', { bubbles: true }))
  })
  assert.ok(requests.includes('/core/v1/admin/routing/pricing-source-snapshot'))
  assert.equal(writes.length, 0)
  await clickButton('Confirm', row)
  await until(() => confirm() === undefined)
  assert.deepEqual(
    writes.map(({ path }) => path),
    ['/core/v1/admin/routing/prices/preview', '/core/v1/admin/routing/prices']
  )
  const after = writes[1].body.prices as ReturnType<
    typeof configuration
  >['prices']
  assert.equal(after.rules[0].group_multiplier_ppm, 1250000)
  assert.equal(field.value, '1.25')
})

test('group pricing creates, renames, disables, enables and deletes a group with readback', async () => {
  section = 'group-pricing'
  const { container, writes } = await mount()
  await until(() => container.textContent?.includes('Add group') === true)
  const dialog = () => document.querySelector('[role="dialog"]')
  const groupRow = () =>
    Array.from(container.querySelectorAll('tbody tr')).find(
      (row) =>
        row.querySelector('td:nth-child(2)')?.textContent === 'routing-team'
    )
  async function typeInto(field: HTMLInputElement, value: string) {
    const setValue = Object.getOwnPropertyDescriptor(
      dom.HTMLInputElement.prototype,
      'value'
    )?.set
    assert.ok(setValue)
    await act(async () => {
      setValue.call(field, value)
      field.dispatchEvent(new Event('input', { bubbles: true }))
    })
  }

  await clickButton('Add group', container)
  await until(() => !!dialog()?.querySelector('input'))
  const create = dialog()
  assert.ok(create)
  const [id, multiplier] = create.querySelectorAll('input')
  await typeInto(id, 'routing-team')
  await typeInto(multiplier, '0.25')
  await clickButton('Save', create)
  await until(() => !!groupRow() && !dialog())
  assert.equal(groupRow()?.querySelector('input')?.value, '0.25')

  await clickButton('Rename', groupRow())
  await until(() => !!dialog()?.querySelector('input'))
  const rename = dialog()
  assert.ok(rename)
  const displayName = rename.querySelector('input')
  assert.ok(displayName)
  await typeInto(displayName, 'Routing team')
  await clickButton('Save', rename)
  await until(
    () =>
      groupRow()?.querySelector('td')?.textContent === 'Routing team' &&
      !dialog()
  )

  await clickButton('Disable', groupRow())
  await until(
    () => dialog()?.textContent?.includes('Disable Routing team?') === true
  )
  const disable = dialog()
  assert.ok(disable)
  await clickButton('Disable', disable)
  await until(
    () => groupRow()?.textContent?.includes('Disabled') === true && !dialog()
  )
  assert.equal(groupRow()?.querySelector('input')?.value, '0.25')
  assert.equal(groupRow()?.querySelector('td')?.textContent, 'Routing team')

  await clickButton('Enable', groupRow())
  await until(
    () => dialog()?.textContent?.includes('Enable Routing team?') === true
  )
  const enable = dialog()
  assert.ok(enable)
  await clickButton('Enable', enable)
  await until(
    () => groupRow()?.textContent?.includes('Enabled') === true && !dialog()
  )
  assert.equal(groupRow()?.querySelector('input')?.value, '0.25')

  await clickButton('Delete', groupRow())
  await until(
    () => dialog()?.textContent?.includes('Past charges are kept.') === true
  )
  const remove = dialog()
  assert.ok(remove)
  await clickButton('Delete', remove)
  await until(() => !groupRow() && !dialog())
  assert.deepEqual(
    writes
      .filter(({ path }) => path.endsWith('/preview'))
      .map(({ body }) => body.change),
    [
      { operation: 'create', group: 'routing-team', multiplier_ppm: 250000 },
      {
        operation: 'rename',
        group: 'routing-team',
        display_name: 'Routing team',
      },
      { operation: 'set_enabled', group: 'routing-team', enabled: false },
      { operation: 'set_enabled', group: 'routing-team', enabled: true },
      { operation: 'delete', group: 'routing-team' },
    ]
  )
  assert.equal(writes.length, 10)
})

test('unavailable native configuration does not open a price editor', async () => {
  section = 'model-pricing'
  const { container, requests } = await mount(false)
  await until(
    () => container.textContent?.includes('Capability unavailable') === true
  )
  assert.ok(!requests.includes('/core/v1/admin/routing/configuration'))
  assert.equal(container.querySelector('textarea'), null)
})

async function clickButton(label: string, within: ParentNode = document) {
  const button = [...within.querySelectorAll<HTMLButtonElement>('button')].find(
    (element) => element.textContent === label
  )
  assert.ok(button, `Missing button: ${label}`)
  await act(async () => button.click())
}
test('an ordinary session cannot read native administrative prices', async () => {
  section = 'model-pricing'
  const { container, requests } = await mount(true, 1)
  await until(
    () =>
      container.textContent?.includes('Administrator access required') === true
  )
  assert.ok(!requests.includes('/api/channel/ops'))
  assert.ok(!requests.includes('/core/v1/admin/routing/configuration'))
})

function prepareOfficialCatalog(config: NativeConfiguration) {
  const price = {
    source: 'manual',
    source_unit: 'USD/1M tokens',
    rates: {
      input: 2_000_000,
      output: 6_000_000,
      cache_read: 0,
      cache_write: 0,
      request: 0,
    },
  } as const
  config.bindings.official_prices = {
    models: {
      'imported-model': price,
      'imported-model-copy': {
        ...price,
        rates: { ...price.rates, input: 4_000_000 },
      },
    },
    follows: { 'existing-latest': 'imported-model' },
    group_multipliers_ppm: { default: 750_000 },
    speed_multipliers_ppm: { fast: 1_000_000, ultrafast: 1_000_000 },
  }
}

function modelRow(container: ParentNode, id: string) {
  const row = [...container.querySelectorAll('tbody tr')].find(
    (candidate) => candidate.firstElementChild?.firstChild?.textContent === id
  )
  assert.ok(row, `Missing model: ${id}`)
  return row
}

test('model pricing shows one row per ID and distinguishes missing prices', async () => {
  section = 'model-pricing'
  const { container, requests } = await mount(true, 100, false, (config) => {
    prepareOfficialCatalog(config)
    config.routing.groups.push({ name: 'other-group', enabled: true })
    config.routing.routes.push({
      ...config.routing.routes[1],
      id: 99,
      group: 'other-group',
    })
  })
  await until(() => container.querySelector('tbody tr') !== null)
  assert.equal(container.querySelector('[role="tab"]'), null)
  assert.doesNotMatch(
    container.textContent ?? '',
    /Price rules|Upstream cost|Router pricing|other-group|Multiplier/
  )
  assert.equal(
    [...container.querySelectorAll('tbody tr')].filter(
      (row) => row.firstElementChild?.textContent === 'imported-model'
    ).length,
    1
  )
  const follower = modelRow(container, 'existing-latest')
  assert.match(follower.textContent ?? '', /Follows imported-model/)
  assert.deepEqual(
    [...follower.querySelectorAll('td')]
      .slice(1, 3)
      .map((cell) => cell.textContent),
    ['2', '6']
  )
  assert.match(
    modelRow(container, 'deepseek-search').textContent ?? '',
    /No official price/
  )
  assert.ok(requests.includes('/core/v1/admin/routing/configuration'))
  assert.ok(
    !requests.includes('/core/v1/admin/routing/pricing-source-snapshot')
  )
  assert.ok(!requests.some((url) => url.startsWith('/api/option')))
})

test('model pricing displays published scalar and tiered rates without an official catalog entry', async () => {
  section = 'model-pricing'
  const { container, writes } = await mount(true, 100, false, (config) => {
    const scalar = config.prices.rules[0]
    config.routing.groups.push({ name: 'inactive-group', enabled: false })
    config.routing.routes.push({
      ...config.routing.routes[1],
      id: 99,
      group: 'inactive-group',
    })
    config.prices.rules.push(
      {
        ...scalar,
        id: 51,
        group: 'inactive-group',
        rates: { ...(scalar.rates as object), input: 99000000 },
      },
      {
        ...scalar,
        id: 52,
        model: 'imported-model-copy',
        billing_mode: 'tiered_decimal',
        tiered: {
          tiers: [
            {
              rates: {
                input: { numerator: 1, denominator: 2 },
                output: { numerator: 3, denominator: 1 },
              },
            },
            {
              rates: {
                input: { numerator: 1, denominator: 1 },
                output: { numerator: 6, denominator: 1 },
              },
            },
          ],
        },
      }
    )
  })
  await until(() => container.querySelector('tbody tr') !== null)
  const values = (model: string) =>
    [...modelRow(container, model).querySelectorAll('td')]
      .slice(1, 4)
      .map((cell) => cell.textContent)
  assert.deepEqual(values('imported-model'), [
    '2',
    '6',
    'Published routing price',
  ])
  assert.deepEqual(values('imported-model-copy'), [
    '0.5 / 1',
    '3 / 6',
    'Published routing price',
  ])
  assert.deepEqual(values('deepseek-search'), ['—', '—', 'No official price'])
  assert.equal(writes.length, 0)
})

test('following an existing model replaces a direct price only after preview and publication', async () => {
  section = 'model-pricing'
  const { container, writes } = await mount(
    true,
    100,
    false,
    prepareOfficialCatalog
  )
  await until(() => container.querySelector('tbody tr') !== null)
  await clickButton('Edit', modelRow(container, 'imported-model-copy'))
  await until(() => document.querySelector('[role="dialog"] select') !== null)
  const choice = document.querySelector<HTMLSelectElement>(
    '[role="dialog"] select'
  )
  assert.ok(choice)
  assert.equal(choice.value, '')
  assert.ok(
    [...choice.options].some((option) => option.value === 'existing-latest')
  )
  assert.ok(
    ![...choice.options].some(
      (option) => option.value === 'imported-model-copy'
    )
  )
  assert.doesNotMatch(
    document.querySelector('[role="dialog"]')?.textContent ?? '',
    /OpenRouter-compatible channel/
  )
  await act(async () => {
    choice.value = 'existing-latest'
    choice.dispatchEvent(new Event('change', { bubbles: true }))
  })
  assert.equal(writes.length, 0)
  await clickButton('Preview changes')
  await until(
    () => document.body.textContent?.includes('Publish prices') === true
  )
  const { official_prices: preview } = writes[0].body
    .bindings as NativeConfiguration['bindings']
  assert.equal(preview?.follows?.['imported-model-copy'], 'existing-latest')
  assert.ok(!Object.hasOwn(preview?.models ?? {}, 'imported-model-copy'))
  assert.deepEqual(preview?.group_multipliers_ppm, { default: 750_000 })
  assert.deepEqual(
    (writes[0].body.prices as NativeConfiguration['prices']).rules,
    configuration().prices.rules
  )
  await clickButton('Publish prices')
  await until(
    () =>
      modelRow(container, 'imported-model-copy').textContent?.includes(
        'Follows existing-latest'
      ) === true
  )
  assert.equal(writes.length, 2)
  assert.equal(writes[1].body.confirmation_digest, 'c'.repeat(64))
  assert.deepEqual(writes[1].body.bindings, writes[0].body.bindings)
})

test('root official price requirement uses preview and explicit confirmation', async () => {
  section = 'model-pricing'
  const { container, writes } = await mount(
    true,
    100,
    false,
    prepareOfficialCatalog
  )
  await until(
    () => container.textContent?.includes('Require official prices') === true
  )
  await clickButton('Require official prices')
  await until(() => document.querySelector('[role="dialog"]') !== null)
  assert.equal(writes.length, 1)
  assert.equal(writes[0].path, '/core/v1/admin/routing/configuration/preview')
  await clickButton('Confirm and publish')
  await until(
    () =>
      container.textContent?.includes('Stop requiring official prices') === true
  )
  assert.equal(writes.length, 2)
  const { official_prices: published } = writes[1].body
    .bindings as NativeConfiguration['bindings']
  assert.equal(published?.require_verified, true)
  assert.equal(published?.follows?.['existing-latest'], 'imported-model')
})

test('a rejected requirement lists the exact missing prices and multipliers without publishing', async () => {
  section = 'model-pricing'
  const { container, writes } = await mount(
    true,
    100,
    true,
    prepareOfficialCatalog
  )
  await until(
    () => container.textContent?.includes('Require official prices') === true
  )
  await clickButton('Require official prices')
  await until(() => container.querySelector('[role="alert"] li') !== null)
  assert.deepEqual(
    [...container.querySelectorAll('[role="alert"] li')].map(
      (item) => item.textContent
    ),
    ['deepseek-search', 'default']
  )
  assert.equal(writes.length, 1)
  assert.equal(document.querySelector('[role="dialog"]'), null)
})
