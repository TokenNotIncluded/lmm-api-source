/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { after, afterEach, test } from 'node:test'

import { Window } from 'happy-dom'

import type { NativeConfiguration } from '../native-api'

const dom = new Window()
// Happy DOM rejects cancelled WAAPI promises; this suite tests data/navigation,
// so use Motion's non-WAAPI path while retaining the actual UI and request code.
Object.defineProperty(dom.Element.prototype, 'animate', {
  configurable: true,
  value: undefined,
})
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
  writable: true,
  value: true,
})
const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { QueryClient, QueryClientProvider } =
  await import('@tanstack/react-query')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const { NativeRoutingManagement } = await import('./native-routing-management')
const adapter = api.defaults.adapter
const request = api.request
const previous = useAuthStore.getState().auth
const i18n = createInstance()
await i18n
  .use(initReactI18next)
  .init({ lng: 'en', resources: { en: { translation: {} } } })
let dispose: (() => Promise<void>) | undefined
afterEach(async () => {
  await dispose?.()
  dispose = undefined
  api.request = request
  api.defaults.adapter = adapter
  useAuthStore.setState({ auth: previous })
  document.body.replaceChildren()
})
after(() => dom.close())
function login(sid = 'synthetic-routing-editor', role = 10, userId = 501) {
  useAuthStore.getState().auth.setBundle({
    access_token: 'synthetic-channel-session-token',
    token_type: 'Bearer',
    access_expires_at: 2_000_000_000,
    user: { id: userId, role, username: 'synthetic-admin' },
    session: {
      sid,
      current: true,
      login_method: 'password',
      ip: '127.0.0.1',
      user_agent: 'synthetic',
      created_at: 1,
      last_active_at: 1,
      expires_at: 2_000_000_000,
    },
  })
}
function fixture() {
  const names: NativeConfiguration['bindings']['names'] = {
    1: 'Private provider',
  }
  return {
    version: { routing: 1, pricing: 1 },
    secret_storage_enabled: true,
    routing: {
      version: 1,
      upstreams: [
        {
          id: 1,
          endpoint: 'https://private-provider.example/v1/',
          protocol: 'openai_chat',
          credential: { id: 7, revision: 1 },
          enabled: true,
        },
      ],
      groups: [{ name: 'default', enabled: true }],
      aliases: [],
      routes: [
        {
          id: 1,
          model: 'model-a',
          group: 'default',
          enabled: true,
          speeds: ['standard'],
          targets: [
            {
              id: 1,
              upstream_id: 1,
              upstream_model: 'model-a',
              enabled: true,
              priority: 0,
              weight: 1,
              speeds: ['standard'],
              payload: 'adapt',
              timeout_ms: 30_000,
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
      version: 1,
      rules: [
        {
          id: 1,
          model: 'model-a',
          group: 'default',
          speed: 'standard',
          rates: {
            input: 2,
            output: 4,
            cache_read: 0,
            cache_write: 0,
            request: 0,
          },
          group_multiplier_ppm: 1_000_000,
          speed_multiplier_ppm: 1_000_000,
        },
      ],
    },
    bindings: {
      names,
      contexts: [],
      vendors: {},
      models: {},
      discoveries: {},
      price_drafts: {},
    },
  }
}
const accountingCapabilities = {
  native_channel_observations: true,
  native_channel_usage: true,
  native_channel_counters: true,
  native_balance_probe: true,
  copy_preserve_counters: true,
}
async function mount(
  initialSection: 'channels',
  nativeSecrets = true,
  accounting: Partial<typeof accountingCapabilities> = accountingCapabilities,
  client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: 10_000 } },
  })
) {
  api.defaults.adapter = async (config) => {
    assert.equal(config.url, '/api/channel/ops')
    return {
      config,
      headers: {},
      status: 200,
      statusText: 'OK',
      data: {
        success: true,
        data: {
          native_configuration: true,
          native_secrets: nativeSecrets,
          ...accounting,
        },
      },
    }
  }
  login()
  const container = document.createElement('div')
  document.body.append(container)
  const root = createRoot(container)
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <I18nextProvider i18n={i18n}>
          <NativeRoutingManagement initialSection={initialSection} />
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
async function until(check: () => boolean) {
  for (let attempt = 0; attempt < 100; attempt++) {
    if (check()) return
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 10))
    })
  }
  assert.ok(
    check(),
    'The native management view did not reach the expected state'
  )
}
function button(container: Element, text: string) {
  const value = [...container.querySelectorAll('button')].find(
    (element) => element.textContent === text
  )
  assert.ok(value, `Missing button ${text}`)
  return value as HTMLButtonElement
}

function selectByLabel(container: Element, label: string) {
  return [...container.querySelectorAll('label')]
    .find((item) => item.querySelector('span')?.textContent === label)
    ?.querySelector('select')
}
function statistics(id: number) {
  return {
    id,
    lifetime: {
      complete: false,
      total_usd: null,
      exact_usd_numerator: null,
      exact_usd_denominator: null,
    },
    observation: null,
    response_time: null,
    test_time: null,
    catalog_observation: null,
  }
}
function sortedPage(page = 1) {
  return {
    items: [statistics(page === 1 ? 1 : 26)],
    total: 30,
    page,
    page_size: 25,
    config_version: 1,
    pricing_version: 1,
    statistics_scope: 'channel_display_v1',
    probe_scope: 'model_catalog',
    inference_tested: false,
    snapshot_digest: 'a'.repeat(64),
    pagination_consistency: page === 1 ? 'single_request' : 'digest_checked',
    statistics_snapshot_at: 1,
    balance_units: ['CNY', 'USD'],
    sort_unit: null,
  }
}
test('native operations summary shows full-snapshot counts instead of the visible page only', async () => {
  api.request = (async (options: { url: string }) => ({
    data: {
      success: true,
      data: options.url.endsWith('/configuration')
        ? fixture()
        : {
            ...sortedPage(),
            summary: {
              scope: 'filtered_channels_before_pagination',
              total: 30,
              enabled: 25,
              successful: 15,
              failed: 2,
              untested: 13,
              slow_over_5000ms: 1,
              zero_balance: 2,
              unknown_balance: 8,
              response_samples: 15,
              average_response_time_ms: 2400,
            },
          },
    },
  })) as typeof api.request
  const container = await mount('channels')
  await until(() => !!container.textContent?.includes('Average duration'))
  const summary = container.querySelector('section[aria-label=Summary]')
  assert.ok(summary)
  const balance = [...container.querySelectorAll('article dt')].find(
    (term) => term.textContent === 'Balance'
  )
  assert.equal(balance?.nextElementSibling?.textContent, 'Unknown')
  const metrics = Object.fromEntries(
    Array.from(summary.querySelectorAll('dl > div'), (metric) => [
      metric.querySelector('dt')?.textContent,
      metric.querySelector('dd')?.textContent,
    ])
  )
  assert.deepEqual(metrics, {
    Total: '30',
    Enabled: '25',
    Success: '15',
    Failed: '2',
    Untested: '13',
    'Slow (> 5s)': '1',
    'Zero balances': '2',
    'Unknown balances': '8',
    'Average duration': '2400 ms',
  })
})

test('native pagination carries a digest and a 409 requires a visible return to page one', async () => {
  const config = fixture()
  for (let id = 2; id <= 30; id++) {
    config.routing.upstreams.push({ ...config.routing.upstreams[0], id })
    config.bindings.names[id] = `Provider ${id}`
  }
  const requests: URL[] = []
  let changed = false
  api.request = (async (options: { url: string }) => {
    if (options.url.endsWith('/configuration')) {
      return { data: { success: true, data: config } }
    }
    const url = new URL(options.url, 'http://localhost')
    requests.push(url)
    const page = Number(url.searchParams.get('p'))
    if (page === 2 && changed) {
      throw {
        response: { status: 409, data: { code: 'CHANNEL_SNAPSHOT_CHANGED' } },
      }
    }
    return {
      data: {
        success: true,
        data: {
          ...sortedPage(page),
          pagination_consistency: url.searchParams.has('snapshot_digest')
            ? 'digest_checked'
            : 'single_request',
        },
      },
    }
  }) as typeof api.request
  const container = await mount('channels')
  await until(
    () =>
      !!container.textContent?.includes('Private provider') &&
      !button(container, 'Next').disabled
  )
  assert.equal(container.textContent?.includes('0 ms'), false)
  await act(async () => button(container, 'Next').click())
  await until(() => !!container.textContent?.includes('Provider 26'))
  assert.equal(
    requests.at(-1)?.searchParams.get('snapshot_digest'),
    'a'.repeat(64)
  )
  await act(async () => button(container, 'Previous').click())
  await until(() => !!container.textContent?.includes('Private provider'))
  changed = true
  await act(async () => button(container, 'Next').click())
  await until(
    () => !!container.textContent?.includes('channelSorting.snapshotChanged')
  )
  assert.equal(container.textContent?.includes('Provider 26'), false)
  await act(async () => button(container, 'Retry').click())
  await until(() => !!container.textContent?.includes('Private provider'))
  assert.equal(requests.at(-1)?.searchParams.get('p'), '1')
  assert.equal(requests.at(-1)?.searchParams.has('snapshot_digest'), false)
})

test('channel filters start a new first-page snapshot and discard old batch selection and drafts', async () => {
  const config = paginatedConfiguration()
  config.routing.groups.push({ name: 'team', enabled: true })
  config.routing.upstreams[1].enabled = false
  const requests: URL[] = []
  api.request = (async (options: { url: string; method: string }) => {
    assert.equal(options.method, 'GET')
    if (options.url.endsWith('/configuration')) {
      return { data: { success: true, data: config } }
    }
    const url = new URL(options.url, 'http://localhost')
    requests.push(url)
    const page = Number(url.searchParams.get('p'))
    const filtered =
      url.searchParams.has('status') ||
      url.searchParams.has('group') ||
      url.searchParams.has('protocol')
    return {
      data: {
        success: true,
        data: {
          ...sortedPage(page),
          ...(filtered ? { items: [statistics(2)], total: 1 } : {}),
          snapshot_digest: (filtered ? 'b' : 'a').repeat(64),
          pagination_consistency: url.searchParams.has('snapshot_digest')
            ? 'digest_checked'
            : 'single_request',
        },
      },
    }
  }) as typeof api.request
  const container = await mount('channels')
  await until(
    () => !!container.querySelector('article[aria-label="Private provider"]')
  )
  await act(async () => button(container, 'Next').click())
  await until(
    () => !!container.querySelector('article[aria-label="Provider 26"]')
  )
  assert.equal(
    requests.at(-1)?.searchParams.get('snapshot_digest'),
    'a'.repeat(64)
  )
  const selection =
    container.querySelector<HTMLButtonElement>('[role=checkbox]')
  assert.ok(selection)
  await act(async () => selection.click())
  const batch = required(
    container.querySelector('[data-slot=channel-batch-actions]')
  )
  await act(async () => button(batch, 'Tag').click())
  const tagForm = required(
    container.querySelector('form[aria-label="Set tag for selected channels"]')
  )
  await changeInput(
    required(tagForm.querySelector('input')),
    'Previous page tag'
  )
  const status = selectByLabel(container, 'Status')
  assert.ok(status)
  await act(async () => {
    status.value = 'disabled'
    status.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await until(
    () => !!container.querySelector('article[aria-label="Provider 2"]')
  )
  assert.equal(requests.at(-1)?.searchParams.get('status'), 'disabled')
  assert.equal(requests.at(-1)?.searchParams.get('p'), '1')
  assert.equal(requests.at(-1)?.searchParams.has('snapshot_digest'), false)
  assert.equal(
    container.querySelector('[data-slot=channel-batch-actions]'),
    null
  )
  assert.equal(
    container.querySelector('form[aria-label="Set tag for selected channels"]'),
    null
  )
  const protocol = required(selectByLabel(container, 'Protocol'))
  await act(async () => {
    protocol.value = 'anthropic_messages'
    protocol.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await until(
    () => requests.at(-1)?.searchParams.get('protocol') === 'anthropic_messages'
  )
  assert.equal(requests.at(-1)?.searchParams.get('status'), 'disabled')
  assert.equal(requests.at(-1)?.searchParams.has('snapshot_digest'), false)
  const group = selectByLabel(container, 'Group')
  assert.ok(group)
  await act(async () => {
    group.value = 'team'
    group.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await until(
    () =>
      requests.at(-1)?.searchParams.get('group') === 'team' &&
      !button(container, 'Refresh').disabled
  )
  assert.equal(requests.at(-1)?.searchParams.get('status'), 'disabled')
  assert.equal(requests.at(-1)?.searchParams.get('p'), '1')
  assert.equal(requests.at(-1)?.searchParams.has('snapshot_digest'), false)
  await act(async () => button(container, 'Clear filters').click())
  await until(
    () => !!container.querySelector('article[aria-label="Private provider"]')
  )
  assert.equal(requests.at(-1)?.searchParams.has('status'), false)
  assert.equal(requests.at(-1)?.searchParams.has('group'), false)
  assert.equal(requests.at(-1)?.searchParams.has('protocol'), false)
  assert.equal(requests.at(-1)?.searchParams.has('snapshot_digest'), false)
  await act(async () => button(container, 'Next').click())
  await until(
    () => !!container.querySelector('article[aria-label="Provider 26"]')
  )
  assert.equal(
    container.querySelector('[data-slot=channel-batch-actions]'),
    null
  )
  const restoredSelection = required(
    container.querySelector<HTMLButtonElement>('[role=checkbox]')
  )
  assert.equal(restoredSelection.getAttribute('aria-checked'), 'false')
  await act(async () => restoredSelection.click())
  const newBatch = required(
    container.querySelector('[data-slot=channel-batch-actions]')
  )
  assert.equal(
    container.querySelector('form[aria-label="Set tag for selected channels"]'),
    null
  )
  await act(async () => button(newBatch, 'Tag').click())
  const newTagForm = required(
    container.querySelector('form[aria-label="Set tag for selected channels"]')
  )
  assert.equal(required(newTagForm.querySelector('input')).value, '')
})

function required<T>(value: T | null | undefined): T {
  assert.ok(value)
  return value
}
async function changeInput(input: HTMLInputElement, value: string) {
  const setter = Object.getOwnPropertyDescriptor(
    dom.HTMLInputElement.prototype,
    'value'
  )?.set
  assert.ok(setter)
  await act(async () => {
    setter.call(input, value)
    input.dispatchEvent(new Event('input', { bubbles: true }))
  })
}

test('channel search includes active models and status and group filters work without statistics', async () => {
  const config: NativeConfiguration = fixture()
  config.routing.upstreams.push({
    ...config.routing.upstreams[0],
    id: 2,
    protocol: 'anthropic_messages',
    enabled: false,
  })
  config.bindings.names[2] = 'Team provider'
  config.routing.groups.push(
    { name: 'team', enabled: true },
    { name: 'retired', enabled: false }
  )
  config.routing.routes.push(
    {
      ...config.routing.routes[0],
      id: 2,
      model: 'team-model',
      group: 'team',
      targets: [
        { ...config.routing.routes[0].targets[0], id: 2, upstream_id: 2 },
      ],
    },
    {
      ...config.routing.routes[0],
      id: 3,
      model: 'retired-model',
      group: 'retired',
    }
  )
  api.request = (async (options: { method: string }) => {
    assert.equal(options.method, 'GET')
    return { data: { success: true, data: config } }
  }) as typeof api.request
  const container = await mount('channels', true, {
    native_channel_observations: false,
  })
  await until(() => container.querySelectorAll('article').length === 2)
  const search = required(
    container.querySelector<HTMLInputElement>('input[aria-label="Search"]')
  )
  await changeInput(search, '  model-a  ')
  assert.equal(container.querySelectorAll('article').length, 1)
  assert.ok(container.querySelector('article[aria-label="Private provider"]'))
  await changeInput(search, 'retired-model')
  assert.equal(container.querySelector('article'), null)
  await act(async () => button(container, 'Clear filters').click())
  const select = (label: string) =>
    required(
      [...container.querySelectorAll('label')]
        .find((item) => item.querySelector('span')?.textContent === label)
        ?.querySelector('select')
    )
  const protocol = select('Protocol')
  await act(async () => {
    protocol.value = 'anthropic_messages'
    protocol.dispatchEvent(new Event('change', { bubbles: true }))
  })
  assert.equal(container.querySelectorAll('article').length, 1)
  assert.ok(container.querySelector('article[aria-label="Team provider"]'))
  const group = select('Group')
  assert.deepEqual(
    [...group.options].map((option) => option.value),
    ['', 'default', 'team']
  )
  await act(async () => {
    group.value = 'team'
    group.dispatchEvent(new Event('change', { bubbles: true }))
  })
  assert.equal(container.querySelectorAll('article').length, 1)
  assert.ok(container.querySelector('article[aria-label="Team provider"]'))
  const status = select('Status')
  await act(async () => {
    status.value = 'enabled'
    status.dispatchEvent(new Event('change', { bubbles: true }))
  })
  assert.equal(container.querySelector('article'), null)
  assert.ok(container.textContent?.includes('No results found'))
  const applied = 'dl[aria-label="Filter"]'
  assert.deepEqual(
    [...container.querySelectorAll(`${applied} dd`)].map(
      (item) => item.textContent
    ),
    ['Enabled', 'team', 'Anthropic Messages']
  )
  await act(async () => button(container, 'Clear').click())
  assert.equal(container.querySelector(applied), null)
  assert.equal(status.value, 'all')
  assert.equal(group.value, '')
  assert.equal(protocol.value, '')
  assert.equal(container.querySelectorAll('article').length, 2)
})

test('balance unit choices are explicit and never silently select or convert a currency', async () => {
  const requests: URL[] = []
  api.request = (async (options: { url: string }) => {
    if (options.url.endsWith('/configuration')) {
      return { data: { success: true, data: fixture() } }
    }
    const url = new URL(options.url, 'http://localhost')
    requests.push(url)
    return {
      data: {
        success: true,
        data: { ...sortedPage(), sort_unit: url.searchParams.get('sort_unit') },
      },
    }
  }) as typeof api.request
  const container = await mount('channels')
  await until(
    () =>
      !!container.textContent?.includes('channelSorting.balanceObservedAt') ||
      (!!container.textContent?.includes('Private provider') &&
        selectByLabel(container, 'Sort by')?.disabled === false)
  )
  const sort = selectByLabel(container, 'Sort by')
  assert.ok(sort)
  await act(async () => {
    sort.value = 'balance'
    sort.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await until(() => !!selectByLabel(container, 'channelSorting.balanceUnit'))
  const unit = selectByLabel(container, 'channelSorting.balanceUnit')
  assert.ok(unit)
  assert.equal(unit.value, '')
  assert.deepEqual(
    [...unit.options].map((option) => option.value),
    ['', 'CNY', 'USD']
  )
  const count = requests.length
  await act(async () => {
    unit.value = 'USD'
    unit.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await until(() => requests.length > count)
  assert.equal(requests.at(-1)?.searchParams.get('sort_unit'), 'USD')
  assert.equal(requests.at(-1)?.searchParams.has('snapshot_digest'), false)
})

async function chooseSort(container: Element, value: string) {
  const sort = selectByLabel(container, 'Sort by')
  assert.ok(sort)
  assert.equal(sort.disabled, false)
  await act(async () => {
    sort.value = value
    sort.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await until(
    () =>
      !!container.textContent?.includes('Private provider') &&
      !button(container, 'Next').disabled
  )
}
function paginatedConfiguration() {
  const config = fixture()
  for (let id = 2; id <= 30; id++) {
    config.routing.upstreams.push({ ...config.routing.upstreams[0], id })
    config.bindings.names[id] = `Provider ${id}`
  }
  return config
}
test('production 10s cache: A to B to cached A revalidates A before its uncached second page', async () => {
  const config = paginatedConfiguration()
  const requests: URL[] = []
  api.request = (async (options: { url: string }) => {
    if (options.url.endsWith('/configuration')) {
      return { data: { success: true, data: config } }
    }
    const url = new URL(options.url, 'http://localhost')
    requests.push(url)
    const page = Number(url.searchParams.get('p'))
    const digest = (
      url.searchParams.get('sort_by') === 'id' ? 'a' : 'b'
    ).repeat(64)
    return {
      data: {
        success: true,
        data: {
          ...sortedPage(page),
          snapshot_digest: digest,
          pagination_consistency: url.searchParams.has('snapshot_digest')
            ? 'digest_checked'
            : 'single_request',
        },
      },
    }
  }) as typeof api.request
  const container = await mount('channels')
  await until(
    () =>
      !!container.textContent?.includes('Private provider') &&
      !button(container, 'Next').disabled
  )
  await chooseSort(container, 'response_time')
  await chooseSort(container, 'id')
  assert.equal(
    requests.filter(
      (url) =>
        url.searchParams.get('sort_by') === 'id' &&
        url.searchParams.get('p') === '1'
    ).length,
    2
  )
  await act(async () => button(container, 'Next').click())
  await until(() => !!container.textContent?.includes('Provider 26'))
  assert.equal(requests.at(-1)?.searchParams.get('p'), '2')
  assert.equal(
    requests.at(-1)?.searchParams.get('snapshot_digest'),
    'a'.repeat(64)
  )
})
test('production 10s cache: cached continuation stays hidden until server digest validation and 409 clears it', async () => {
  const config = paginatedConfiguration()
  const requests: URL[] = []
  let changed = false
  let rejectContinuation: (() => void) | undefined
  api.request = (async (options: { url: string }) => {
    if (options.url.endsWith('/configuration')) {
      return { data: { success: true, data: config } }
    }
    const url = new URL(options.url, 'http://localhost')
    requests.push(url)
    const page = Number(url.searchParams.get('p'))
    if (changed && page === 2) {
      await new Promise<void>((_resolve, reject) => {
        rejectContinuation = () =>
          reject({
            response: {
              status: 409,
              data: { code: 'CHANNEL_SNAPSHOT_CHANGED' },
            },
          })
      })
    }
    return {
      data: {
        success: true,
        data: {
          ...sortedPage(page),
          pagination_consistency: url.searchParams.has('snapshot_digest')
            ? 'digest_checked'
            : 'single_request',
        },
      },
    }
  }) as typeof api.request
  const container = await mount('channels')
  await until(
    () =>
      !!container.textContent?.includes('Private provider') &&
      !button(container, 'Next').disabled
  )
  await act(async () => button(container, 'Next').click())
  await until(() => !!container.textContent?.includes('Provider 26'))
  assert.match(container.textContent ?? '', /Page 2 \/ 2/)
  await act(async () => button(container, 'Previous').click())
  await until(
    () =>
      !!container.textContent?.includes('Private provider') &&
      !button(container, 'Next').disabled
  )
  changed = true
  await act(async () => button(container, 'Next').click())
  await until(() => rejectContinuation !== undefined)
  assert.equal(
    requests.filter((url) => url.searchParams.get('p') === '2').length,
    2
  )
  assert.equal(
    requests.at(-1)?.searchParams.get('snapshot_digest'),
    'a'.repeat(64)
  )
  assert.equal(container.textContent?.includes('Provider 26'), false)
  assert.doesNotMatch(container.textContent ?? '', /Page \d+ \/ \d+/)
  await act(async () => rejectContinuation?.())
  await until(
    () => !!container.textContent?.includes('channelSorting.snapshotChanged')
  )
  assert.equal(container.textContent?.includes('Provider 26'), false)
  assert.doesNotMatch(container.textContent ?? '', /Page \d+ \/ \d+/)
})

test('an owner switch cancels the old listing and its late response cannot seed the new owner continuation or units', async () => {
  let releaseOld: (() => void) | undefined
  let oldSignal: AbortSignal | undefined
  const requests: URL[] = []
  api.request = (async (options: {
    url: string
    method: string
    signal?: AbortSignal
    authScope: { userId: number }
  }) => {
    assert.equal(options.method, 'GET')
    const oldOwner = options.authScope.userId === 501
    if (options.url.endsWith('/configuration')) {
      const config = paginatedConfiguration()
      if (!oldOwner) config.bindings.names[1] = 'Replacement provider'
      return { data: { success: true, data: config } }
    }
    const url = new URL(options.url, 'http://localhost')
    assert.equal(url.pathname, '/api/channel')
    requests.push(url)
    if (oldOwner) {
      oldSignal = options.signal
      // Deliberately ignore transport cancellation: the response is still late.
      await new Promise<void>((resolve) => {
        releaseOld = resolve
      })
    }
    const page = Number(url.searchParams.get('p'))
    return {
      data: {
        success: true,
        data: {
          ...sortedPage(page),
          snapshot_digest: (oldOwner ? 'a' : 'b').repeat(64),
          balance_units: [oldOwner ? 'JPY' : 'EUR'],
          pagination_consistency: url.searchParams.has('snapshot_digest')
            ? 'digest_checked'
            : 'single_request',
        },
      },
    }
  }) as typeof api.request
  const container = await mount('channels')
  await until(() => releaseOld !== undefined)
  assert.equal(button(container, 'Create Channel').disabled, false)
  await act(async () => button(container, 'Create Channel').click())
  const editor = document.querySelector('[role=dialog]')
  assert.ok(editor)
  const name = [...editor.querySelectorAll('label')]
    .find((item) => item.querySelector('span')?.textContent === 'Name')
    ?.querySelector('input')
  assert.ok(name)
  assert.ok(editor.querySelector('input[type=password]'))
  await act(async () => login('replacement-statistics-owner', 10, 502))
  await until(() => !!container.textContent?.includes('Replacement provider'))
  assert.equal(oldSignal?.aborted, true)
  assert.equal(name.isConnected, false)
  assert.equal(document.querySelector('[role=dialog] textarea'), null)
  assert.equal(
    document.querySelector('[role=dialog] input[type=password]'),
    null
  )
  await act(async () => releaseOld?.())
  assert.equal(container.textContent?.includes('Private provider'), false)
  await act(async () => button(container, 'Next').click())
  await until(() => !!container.textContent?.includes('Provider 26'))
  assert.equal(
    requests.at(-1)?.searchParams.get('snapshot_digest'),
    'b'.repeat(64)
  )
  const sort = selectByLabel(container, 'Sort by')
  assert.ok(sort)
  assert.equal(sort.disabled, false)
  await act(async () => {
    sort.value = 'balance'
    sort.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await until(() => !!selectByLabel(container, 'channelSorting.balanceUnit'))
  const unit = selectByLabel(container, 'channelSorting.balanceUnit')
  assert.ok(unit)
  assert.deepEqual(
    [...unit.options].map((x) => x.value),
    ['', 'EUR']
  )
})

test('a cancelled search response cannot replace current units or digest and listing updates preserve the editor draft', async () => {
  let releaseOld: (() => void) | undefined
  let oldSignal: AbortSignal | undefined
  const requests: URL[] = []
  api.request = (async (options: {
    url: string
    method: string
    signal?: AbortSignal
  }) => {
    assert.equal(options.method, 'GET')
    if (options.url.endsWith('/configuration')) {
      return { data: { success: true, data: paginatedConfiguration() } }
    }
    const url = new URL(options.url, 'http://localhost')
    assert.equal(url.pathname, '/api/channel')
    requests.push(url)
    const oldSearch = url.searchParams.get('keyword') === 'older'
    if (oldSearch) {
      oldSignal = options.signal
      await new Promise<void>((resolve) => {
        releaseOld = resolve
      })
    }
    const page = Number(url.searchParams.get('p'))
    return {
      data: {
        success: true,
        data: {
          ...sortedPage(page),
          snapshot_digest: (oldSearch ? 'a' : 'c').repeat(64),
          balance_units: [oldSearch ? 'JPY' : 'EUR'],
          pagination_consistency: url.searchParams.has('snapshot_digest')
            ? 'digest_checked'
            : 'single_request',
        },
      },
    }
  }) as typeof api.request
  const container = await mount('channels')
  await until(() => !!container.textContent?.includes('Private provider'))
  assert.equal(button(container, 'Create Channel').disabled, false)
  await act(async () => button(container, 'Create Channel').click())
  const editor = document.querySelector('[role=dialog]')
  assert.ok(editor)
  const name = [...editor.querySelectorAll('label')]
    .find((item) => item.querySelector('span')?.textContent === 'Name')
    ?.querySelector('input')
  assert.ok(name)
  const inputSetter = Object.getOwnPropertyDescriptor(
    dom.HTMLInputElement.prototype,
    'value'
  )?.set
  assert.ok(inputSetter)
  await act(async () => {
    inputSetter.call(name, 'Unsaved owner draft')
    name.dispatchEvent(new Event('input', { bubbles: true }))
  })
  const textarea = editor.querySelector('textarea')
  assert.ok(textarea)
  const draft = textarea.value
  assert.equal(JSON.parse(draft).name, 'Unsaved owner draft')
  const search = container.querySelector('input[aria-label=Search]')
  assert.ok(search)
  async function searchFor(value: string) {
    await act(async () => {
      assert.ok(inputSetter)
      assert.ok(search)
      inputSetter.call(search, value)
      search.dispatchEvent(new Event('input', { bubbles: true }))
    })
  }
  await searchFor('older')
  await until(() => releaseOld !== undefined)
  await searchFor('newer')
  await until(
    () =>
      !!container.textContent?.includes('Private provider') &&
      !button(container, 'Next').disabled
  )
  assert.equal(oldSignal?.aborted, true)
  await act(async () => releaseOld?.())
  assert.equal(name.value, 'Unsaved owner draft')
  assert.equal(textarea.value, draft)
  assert.deepEqual(JSON.parse(textarea.value).expected_version, {
    routing: 1,
    pricing: 1,
  })
  await act(async () => button(container, 'Next').click())
  await until(() => !!container.textContent?.includes('Provider 26'))
  assert.equal(
    requests.at(-1)?.searchParams.get('snapshot_digest'),
    'c'.repeat(64)
  )
  const selectField = (label: string) =>
    [...container.querySelectorAll('label')]
      .find((item) => item.querySelector('span')?.textContent === label)
      ?.querySelector('select')
  const sort = selectField('Sort by')
  assert.ok(sort)
  assert.equal(sort.disabled, false)
  await act(async () => {
    sort.value = 'balance'
    sort.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await until(
    () => selectField('channelSorting.balanceUnit')?.disabled === false
  )
  const unit = selectField('channelSorting.balanceUnit')
  assert.ok(unit)
  assert.deepEqual(
    [...unit.options].map((x) => x.value),
    ['', 'EUR']
  )
  assert.equal(name.value, 'Unsaved owner draft')
  assert.equal(textarea.value, draft)
})

test('status shortcuts and individual clears preserve the remaining search and never retain a hidden selection', async () => {
  const config = fixture()
  config.routing.upstreams.push({
    ...config.routing.upstreams[0],
    id: 2,
    endpoint: 'https://team.example/v1/',
    enabled: false,
  })
  config.bindings.names[2] = 'Team provider'
  api.request = (async () => ({
    data: { success: true, data: config },
  })) as typeof api.request
  const container = await mount('channels', true, {
    native_channel_observations: false,
  })
  await until(() => container.querySelectorAll('article').length === 2)
  const search = required(
    container.querySelector<HTMLInputElement>('input[aria-label="Search"]')
  )
  await changeInput(search, 'Private')
  await act(async () =>
    required(
      container.querySelector<HTMLElement>('article [role=checkbox]')
    ).click()
  )
  assert.ok(container.querySelector('[data-slot=channel-batch-actions]'))
  await act(async () => button(container, 'Disabled').click())
  assert.equal(container.querySelectorAll('article').length, 0)
  assert.equal(
    container.querySelector('[data-slot=channel-batch-actions]'),
    null
  )
  await act(async () =>
    required(
      container.querySelector<HTMLButtonElement>('dl[aria-label=Filter] button')
    ).click()
  )
  assert.equal(search.value, 'Private')
  assert.equal(container.querySelectorAll('article').length, 1)
  assert.equal(
    container.querySelector('[data-slot=channel-batch-actions]'),
    null
  )
  await act(async () =>
    required(
      container.querySelector<HTMLButtonElement>(
        'button[aria-label="Clear search"]'
      )
    ).click()
  )
  assert.equal(search.value, '')
  assert.equal(container.querySelectorAll('article').length, 2)
  assert.ok(document.activeElement === search)
})

test('server channel search coalesces rapid edits without leaving stale batch controls', async () => {
  const keywords: string[] = []
  api.request = (async (options: { url: string }) => {
    if (options.url.endsWith('/configuration')) {
      return { data: { success: true, data: fixture() } }
    }
    const keyword = new URL(
      options.url,
      'https://example.test'
    ).searchParams.get('keyword')
    if (keyword) keywords.push(keyword)
    return { data: { success: true, data: sortedPage() } }
  }) as typeof api.request
  const container = await mount('channels')
  await until(() => !!container.querySelector('article'))
  const search = required(
    container.querySelector<HTMLInputElement>('input[aria-label="Search"]')
  )
  await changeInput(search, 'pri')
  await changeInput(search, 'priv')
  await changeInput(search, 'private')
  assert.equal(container.querySelectorAll('article').length, 0)
  await until(() => !!container.querySelector('article'))
  assert.deepEqual(keywords, ['private'])
})
