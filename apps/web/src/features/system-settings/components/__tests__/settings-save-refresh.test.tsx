/*
Copyright (C) 2026 LIghtJUNction
*/
// @ts-expect-error Bun's test module is available only in the test runtime.
import { mock as moduleMock } from 'bun:test'
import assert from 'node:assert/strict'
import { after, afterEach, beforeEach, test } from 'node:test'

import { AxiosError, type AxiosAdapter, type AxiosResponse } from 'axios'
import { Window } from 'happy-dom'
import type { ComponentProps, ReactNode } from 'react'
import type { Root } from 'react-dom/client'

const domWindow = new Window({
  url: 'https://console.example.test/system-settings/content/assistant',
})
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'HTMLInputElement',
  'HTMLButtonElement',
  'Node',
  'Element',
  'Event',
  'MouseEvent',
  'MutationObserver',
  'requestAnimationFrame',
  'cancelAnimationFrame',
  'getComputedStyle',
] as const) {
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: domWindow[key],
  })
}
Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', {
  configurable: true,
  value: true,
})

type ShellProps = { children?: ReactNode }
const Shell = ({ children }: ShellProps) => <div>{children}</div>
let activeTestSection = 'assistant'
moduleMock.module('@tanstack/react-router', () => ({
  useParams: () => ({ section: activeTestSection }),
  useBlocker: () => ({ status: 'idle' }),
}))
moduleMock.module('@/components/layout', () => ({
  SectionPageLayout: Object.assign(Shell, {
    Breadcrumb: Shell,
    Title: Shell,
    Actions: Shell,
    Content: Shell,
  }),
}))
moduleMock.module('@/components/layout/components/page-footer', () => ({
  PageFooterPortal: Shell,
}))
moduleMock.module('../settings-search', () => ({
  SettingsBreadcrumb: () => <span>Settings</span>,
  SettingsSearch: () => null,
}))
moduleMock.module('@/components/page-transition', () => ({ FadeIn: Shell }))

type ToastRecord = { message: string; description?: string }
const errors: ToastRecord[] = []
const warnings: ToastRecord[] = []
const successes: ToastRecord[] = []
moduleMock.module('sonner', () => ({
  toast: {
    error: (message: string, options?: { description?: string }) =>
      errors.push({ message, description: options?.description }),
    warning: (message: string, options?: { description?: string }) =>
      warnings.push({ message, description: options?.description }),
    success: (message: string, options?: { description?: string }) =>
      successes.push({ message, description: options?.description }),
    info: () => {},
  },
}))

const { act, useState } = await import('react')
const { createRoot } = await import('react-dom/client')
const { QueryClient, QueryClientProvider, notifyManager } =
  await import('@tanstack/react-query')
const { Controller, useForm } = await import('react-hook-form')
const { I18nextProvider } = await import('react-i18next')
const { default: i18n } = await import('@/i18n/config')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const { SettingsPage } = await import('../settings-page')
const { useUpdateOptions } = await import('../../hooks/use-update-option')
const { useSettingsForm } = await import('../../hooks/use-settings-form')
const settingsLayout = { ...(await import('../settings-form-layout')) }
const ActualSettingsForm = settingsLayout.SettingsForm
let captureSubmission = false
let submissionOutcome = 'idle'
moduleMock.module('../settings-form-layout', () => ({
  ...settingsLayout,
  SettingsForm: (props: ComponentProps<typeof ActualSettingsForm>) => (
    <ActualSettingsForm
      {...props}
      onSubmit={
        captureSubmission
          ? (event) => {
              submissionOutcome = 'pending'
              // React ignores event-handler promises; observe the real form's outcome.
              void Promise.resolve(props.onSubmit?.(event)).then(
                () => {
                  submissionOutcome = 'saved'
                },
                () => {
                  submissionOutcome = 'rejected'
                }
              )
            }
          : props.onSubmit
      }
    />
  ),
}))
const { SystemInfoSection } = await import('../../general/system-info-section')
notifyManager.setScheduler(queueMicrotask)
await i18n.changeLanguage('en')

type Settings = { AssistantPersona: string }
type Request = {
  method: string
  url: string
  skipBusinessError?: boolean
  skipErrorHandler?: boolean
  values?: Record<string, string>
}
const baseline: Settings = { AssistantPersona: 'Saved persona' }
const unavailable = 'Pricing currency units are unavailable until configured.'
const queryKey = ['system-options'] as const
const requests: Request[] = []
let navigationValue = '{}'
const originalAdapter = api.defaults.adapter
let read: AxiosAdapter
let write: AxiosAdapter
let root: Root
let container: HTMLDivElement
let queryClient: InstanceType<typeof QueryClient>

function response(
  config: Parameters<AxiosAdapter>[0],
  status: number,
  data: unknown
): AxiosResponse {
  return {
    config,
    status,
    data,
    headers: {},
    statusText: status === 200 ? 'OK' : 'Service Unavailable',
  }
}

function loaded(value = baseline.AssistantPersona) {
  return {
    success: true,
    message: '',
    data: [{ key: 'AssistantPersona', value }],
  }
}

function transportFailure(config: Parameters<AxiosAdapter>[0]) {
  return new AxiosError(
    'Request failed with status code 503',
    'ERR_BAD_RESPONSE',
    config,
    undefined,
    response(config, 503, { success: false, message: unavailable })
  )
}

function DraftSection({ settings }: { settings: Settings }) {
  const form = useForm<Settings>({ defaultValues: settings })
  const mutation = useUpdateOptions()
  const { isDirty } = form.formState
  const [outcome, setOutcome] = useState('idle')
  const [saved, setSaved] = useState(settings.AssistantPersona)
  const submit = form.handleSubmit(async (values) => {
    if (!isDirty) {
      setOutcome('unchanged')
      return
    }
    try {
      const receipt = await mutation.mutateAsync(values)
      if (receipt.success) {
        form.reset(values)
        setSaved(values.AssistantPersona)
        setOutcome('saved')
      }
    } catch {
      setOutcome('rejected')
    }
  })
  return (
    <form data-testid='draft-form' onSubmit={submit}>
      <Controller
        control={form.control}
        name='AssistantPersona'
        render={({ field }) => (
          <input aria-label='Assistant persona' {...field} />
        )}
      />
      <button type='submit'>Save</button>
      <output data-testid='dirty'>{isDirty ? 'dirty' : 'clean'}</output>
      <output data-testid='outcome'>{outcome}</output>
      <output data-testid='saved'>{saved}</output>
    </form>
  )
}

async function renderPage(cached = true) {
  if (cached) queryClient.setQueryData(queryKey, loaded())
  await act(async () => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <SettingsPage
            routePath='/system-settings/content/$section'
            defaultSettings={baseline}
            defaultSection='assistant'
            getSectionMeta={() => ({ titleKey: 'AI assistant' })}
            getSectionContent={(_section, settings) => (
              <DraftSection settings={settings} />
            )}
          />
        </I18nextProvider>
      </QueryClientProvider>
    )
  })
}

test('native settings remain available when the legacy options API is unavailable', async () => {
  activeTestSection = 'scripts'
  read = (config) => Promise.reject(transportFailure(config))
  await act(async () => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <SettingsPage
            routePath='/system-settings/operations/$section'
            defaultSettings={baseline}
            defaultSection='scripts'
            independentSections={['scripts']}
            getSectionMeta={() => ({ titleKey: 'Scripts' })}
            getSectionContent={() => (
              <button type='button'>Save repository</button>
            )}
          />
        </I18nextProvider>
      </QueryClientProvider>
    )
  })
  assert.ok(container.textContent?.includes('Save repository'))
  assert.equal(container.querySelector('fieldset[disabled]'), null)
  assert.equal(
    requests.some((request) => request.url === '/api/option/'),
    false
  )
})

async function until(check: () => boolean, label: string) {
  for (let attempt = 0; attempt < 100; attempt += 1) {
    if (check()) return
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 5))
    })
  }
  assert.ok(check(), label)
}

async function edit(value: string) {
  const input = container.querySelector<HTMLInputElement>('input')
  assert.ok(input)
  await act(async () => {
    const setter = Object.getOwnPropertyDescriptor(
      domWindow.HTMLInputElement.prototype,
      'value'
    )?.set
    assert.ok(setter)
    setter.call(input, value)
    input.dispatchEvent(new Event('input', { bubbles: true }))
  })
  await until(
    () =>
      container.querySelector('[data-testid="dirty"]')?.textContent === 'dirty',
    'editing a controlled input must mark the real form dirty'
  )
}

async function save() {
  const button = container.querySelector<HTMLButtonElement>(
    'button[type="submit"]'
  )
  assert.ok(button)
  await act(async () => {
    button.click()
  })
}

function postRequests() {
  return requests.filter((request) => request.method === 'post')
}

beforeEach(() => {
  activeTestSection = 'assistant'
  captureSubmission = false
  submissionOutcome = 'idle'
  errors.length = 0
  warnings.length = 0
  successes.length = 0
  requests.length = 0
  navigationValue = '{}'
  useAuthStore.getState().auth.reset('idle')
  read = async (config) => response(config, 200, loaded())
  write = async (config) =>
    response(config, 200, { success: true, message: '' })
  api.defaults.adapter = async (config) => {
    const method = config.method ?? 'get'
    const body = config.data ? JSON.parse(String(config.data)) : undefined
    requests.push({
      method,
      url: config.url ?? '',
      skipBusinessError: config.skipBusinessError,
      skipErrorHandler: config.skipErrorHandler,
      values: body?.values,
    })
    if (config.url === '/api/site/navigation' && method === 'get') {
      return response(config, 200, {
        success: true,
        message: '',
        data: { value: navigationValue, revision: 1 },
      })
    }
    assert.ok(
      [
        '/api/option/',
        '/api/option/bulk',
        '/api/site/navigation',
        '/api/option/exchange-rate?currency=CNY',
      ].includes(config.url ?? ''),
      'the fixture must never perform an unexpected network request'
    )
    return method === 'get' ? read(config) : write(config)
  }
  queryClient = new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: Infinity },
      mutations: { retry: false },
    },
  })
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(async () => {
  await act(async () => root.unmount())
  queryClient.clear()
  container.remove()
  api.defaults.adapter = originalAdapter
})
after(() => domWindow.close())

for (const capabilities of [
  { read_only: true, partial: true },
  { read_only: true, partial: false },
  { read_only: false, partial: true },
]) {
  test(`limited settings ${JSON.stringify(capabilities)} show actual values without editable defaults`, async () => {
    activeTestSection = 'system-info'
    read = async (config) =>
      response(config, 200, {
        success: true,
        message: '',
        capabilities,
        data: [
          { key: 'ServerAddress', value: 'https://core.example.test' },
          { key: 'RegisterEnabled', value: 'false' },
        ],
      })
    await renderPage(false)
    await until(
      () =>
        Boolean(container.textContent?.includes('https://core.example.test')),
      'the actual returned settings must be visible'
    )
    assert.equal(container.querySelector('form'), null)
    assert.equal(container.querySelector('input'), null)
    assert.doesNotMatch(container.textContent ?? '', /Saved persona/)
    assert.match(container.textContent ?? '', /Server Address/)
    assert.doesNotMatch(container.textContent ?? '', /RegisterEnabled/)
    assert.doesNotMatch(container.textContent ?? '', /Registration Enabled/)
    if (capabilities.partial) {
      assert.match(
        container.textContent ?? '',
        /Only settings supported by this server are shown/
      )
    }
    if (capabilities.read_only) {
      assert.match(container.textContent ?? '', /Read only/)
      assert.match(
        container.textContent ?? '',
        /server address is managed in the deployment configuration/
      )
    }
    const saveButton = [...container.querySelectorAll('button')].find(
      (button) => button.textContent === 'Save Settings'
    )
    assert.equal(saveButton, undefined)
    assert.ok(requests.every((request) => request.method === 'get'))
  })
}

for (const scenario of [
  {
    name: 'advertised with a returned value',
    writable: true,
    returned: true,
    readOnly: false,
  },
  {
    name: 'absent from writable keys',
    writable: false,
    returned: true,
    readOnly: false,
  },
  {
    name: 'missing its returned value',
    writable: true,
    returned: false,
    readOnly: false,
  },
  {
    name: 'read-only despite a writable key',
    writable: true,
    returned: true,
    readOnly: true,
  },
]) {
  test(`native IP routing editor is gated when ${scenario.name}`, async () => {
    activeTestSection = 'ip-access-routing'
    const rules = '# Saved policy\nunknown-country: direct\nfallback: direct'
    read = async (config) =>
      response(config, 200, {
        success: true,
        message: '',
        capabilities: {
          read_only: scenario.readOnly,
          partial: true,
          writable_keys: scenario.writable ? ['IPAccessRoutingRules'] : [],
        },
        data: scenario.returned
          ? [{ key: 'IPAccessRoutingRules', value: rules }]
          : [],
      })
    await renderPage(false)
    await until(
      () => Boolean(container.querySelector('.settings-available-content')),
      'the actual server capabilities must settle before asserting editor availability'
    )
    if (scenario.writable && scenario.returned && !scenario.readOnly) {
      await until(
        () => Boolean(container.querySelector('textarea')),
        'the native capability must mount the real IP routing editor'
      )
      assert.equal(container.querySelector('textarea')?.value, rules)
      assert.ok(
        [...container.querySelectorAll('button')].some(
          (button) => button.textContent === 'Replace draft with region rules'
        )
      )
    } else {
      assert.equal(container.querySelector('form'), null)
      assert.equal(container.querySelector('textarea'), null)
      assert.doesNotMatch(
        container.textContent ?? '',
        /Replace draft with region rules/
      )
      if (scenario.returned) {
        assert.ok(container.textContent?.includes(rules))
      } else {
        assert.match(
          container.textContent ?? '',
          /No settings available in this section/
        )
      }
    }
    assert.ok(requests.every((request) => request.method === 'get'))
  })
}

test('read_only false does not enable non-allowlisted settings', async () => {
  read = async (config) =>
    response(config, 200, {
      success: true,
      message: '',
      capabilities: {
        read_only: false,
        partial: false,
        writable_keys: [
          'Notice',
          'Announcements',
          'console_setting.announcements',
        ],
      },
      data: [
        { key: 'Notice', value: 'Maintenance notice' },
        { key: 'AssistantPersona', value: 'Current persona' },
      ],
    })
  await renderPage(false)
  await until(
    () => Boolean(container.textContent?.includes('Current persona')),
    'the returned non-allowlisted value remains visible'
  )
  assert.equal(container.querySelector('form'), null)
  assert.equal(container.querySelector('input'), null)
  assert.match(container.textContent ?? '', /Assistant persona/)
  assert.doesNotMatch(container.textContent ?? '', /Maintenance notice/)
  assert.match(container.textContent ?? '', /Read only/)
  assert.equal(
    [...container.querySelectorAll('button')].some(
      (button) => button.textContent === 'Save Settings' && !button.disabled
    ),
    false
  )
  assert.ok(requests.every((request) => request.method === 'get'))
})

test('a partial read-only refresh removes cached editable defaults and disables saving', async () => {
  await renderPage()
  await until(
    () => container.querySelector('form') !== null,
    'the cached form must render'
  )
  read = async (config) =>
    response(config, 200, {
      success: true,
      capabilities: { read_only: true, partial: true },
      data: [{ key: 'RegisterEnabled', value: 'true' }],
    })
  await act(async () => {
    await queryClient.invalidateQueries({ queryKey })
  })
  await until(
    () => container.querySelector('form') === null,
    'a restricted projection must not retain the editable full-settings form'
  )
  assert.doesNotMatch(container.textContent ?? '', /Saved persona/)
  assert.doesNotMatch(container.textContent ?? '', /RegisterEnabled/)
  assert.match(
    container.textContent ?? '',
    /No settings available in this section/
  )
  assert.ok(requests.every((request) => request.method === 'get'))
})

test('a failed background refresh retains the same draft while blocking a new write', async () => {
  await renderPage()
  await edit('Unsaved draft')
  const input = container.querySelector('input')
  const form = container.querySelector('form')
  read = async (config) => {
    throw transportFailure(config)
  }
  await act(async () => {
    await queryClient.invalidateQueries({ queryKey })
  })
  await until(
    () => queryClient.getQueryState(queryKey)?.status === 'error',
    'refresh must settle'
  )
  assert.equal(container.querySelector('form'), form)
  assert.equal(container.querySelector('input'), input)
  assert.equal(input?.value, 'Unsaved draft')
  assert.equal(container.querySelector('fieldset')?.disabled, true)
  // Exercise the mutation guard as well as the disabled controls: a portal or
  // programmatic submit must not turn the last successful read into authority.
  await act(async () => {
    form?.dispatchEvent(
      new Event('submit', { bubbles: true, cancelable: true })
    )
  })
  await until(
    () =>
      container.querySelector('[data-testid="outcome"]')?.textContent ===
      'rejected',
    'a stale submission must be rejected'
  )
  assert.equal(postRequests().length, 0)
  assert.equal(
    container.querySelector('[data-testid="dirty"]')?.textContent,
    'dirty'
  )
  assert.match(container.textContent ?? '', /Unable to refresh settings/)
  assert.match(
    container.textContent ?? '',
    /Pricing currency units are unavailable/
  )
  assert.doesNotMatch(
    container.textContent ?? '',
    /Your settings have not been changed/
  )
  assert.equal(
    errors.length,
    1,
    'only the explicitly attempted stale write produces a toast'
  )
  assert.match(errors[0].message, /Capability information is not current/)
  assert.deepEqual(
    requests.map(({ skipBusinessError, skipErrorHandler }) => ({
      skipBusinessError,
      skipErrorHandler,
    })),
    [{ skipBusinessError: true, skipErrorHandler: true }]
  )
})

test('the first failed read shows a full error state with the server reason', async () => {
  read = async (config) => {
    throw transportFailure(config)
  }
  await renderPage(false)
  await until(
    () => queryClient.getQueryState(queryKey)?.status === 'error',
    'initial read must settle'
  )
  assert.equal(container.querySelector('form'), null)
  assert.match(container.textContent ?? '', /Unable to load settings/)
  assert.match(
    container.textContent ?? '',
    /Pricing currency units are unavailable/
  )
  assert.doesNotMatch(
    container.textContent ?? '',
    /Request failed with status code 503/
  )
  assert.equal(errors.length, 0)
})

test('a successful save is acknowledged before its failing refresh and does not write twice', async () => {
  let releaseRefresh!: () => void
  const refreshGate = new Promise<void>((resolve) => {
    releaseRefresh = resolve
  })
  read = async (config) => {
    await refreshGate
    throw transportFailure(config)
  }
  await renderPage()
  await edit('Accepted persona')
  const form = container.querySelector('form')
  await save()
  await until(
    () =>
      container.querySelector('[data-testid="outcome"]')?.textContent ===
      'saved',
    'mutateAsync must resolve while the independent refresh remains pending'
  )
  assert.equal(
    container.querySelector('[data-testid="dirty"]')?.textContent,
    'clean'
  )
  assert.equal(
    container.querySelector('[data-testid="saved"]')?.textContent,
    'Accepted persona'
  )
  assert.equal(queryClient.getQueryState(queryKey)?.fetchStatus, 'fetching')
  assert.equal(postRequests().length, 1)
  assert.deepEqual(postRequests()[0]?.values, {
    AssistantPersona: 'Accepted persona',
  })
  await act(async () => releaseRefresh())
  await until(
    () => queryClient.getQueryState(queryKey)?.status === 'error',
    'post-save refresh must settle'
  )
  await until(
    () => warnings.length > 0,
    'refresh failure must be reported independently'
  )
  assert.equal(container.querySelector('form'), form)
  assert.equal(
    container.querySelector('[data-testid="outcome"]')?.textContent,
    'saved'
  )
  assert.equal(
    container.querySelector('[data-testid="dirty"]')?.textContent,
    'clean'
  )
  assert.equal(errors.length, 0)
  assert.equal(successes.length, 1)
  assert.match(
    JSON.stringify(warnings),
    /Pricing currency units are unavailable/
  )
  await save()
  await until(
    () =>
      container.querySelector('[data-testid="outcome"]')?.textContent ===
      'unchanged',
    'an unchanged form must not resubmit a successful write'
  )
  assert.equal(postRequests().length, 1)
  assert.ok(
    requests
      .filter(({ method }) => method === 'get')
      .every(
        ({ skipBusinessError, skipErrorHandler }) =>
          skipBusinessError && skipErrorHandler
      )
  )
})

for (const failure of ['HTTP 503', 'business failure'] as const) {
  test(`${failure} rejects the write, retains the dirty draft, and reports the body reason once`, async () => {
    write = async (config) => {
      if (failure === 'HTTP 503') throw transportFailure(config)
      return response(config, 200, { success: false, message: unavailable })
    }
    await renderPage()
    await edit('Keep this draft')
    const input = container.querySelector('input')
    await save()
    await until(
      () =>
        container.querySelector('[data-testid="outcome"]')?.textContent ===
        'rejected',
      'transport and business failures must both reject mutateAsync'
    )
    assert.equal(container.querySelector('input'), input)
    assert.equal(input?.value, 'Keep this draft')
    assert.equal(
      container.querySelector('[data-testid="dirty"]')?.textContent,
      'dirty'
    )
    assert.equal(
      container.querySelector('[data-testid="saved"]')?.textContent,
      baseline.AssistantPersona
    )
    assert.equal(postRequests().length, 1)
    assert.equal(
      errors.length,
      1,
      'one write failure must produce one error toast'
    )
    assert.equal(errors[0]?.message, unavailable)
    assert.equal(successes.length, 0)
    assert.equal(warnings.length, 0)
    assert.equal(requests.filter(({ method }) => method === 'get').length, 0)
  })
}

test('notice refresh retains edits and reset uses the latest server value', async () => {
  activeTestSection = 'notice'
  let notice = 'Published notice'
  read = async (config) =>
    response(config, 200, {
      success: true,
      capabilities: {
        read_only: false,
        partial: true,
        writable_keys: ['Notice'],
      },
      data: [{ key: 'Notice', value: notice }],
    })
  await renderPage(false)
  const input = () => container.querySelector('textarea')
  await until(() => input()?.value === notice, 'notice loads')
  const editor = input()
  assert.ok(editor)
  const setter = Object.getOwnPropertyDescriptor(
    domWindow.HTMLTextAreaElement.prototype,
    'value'
  )?.set
  assert.ok(setter)
  await act(async () => {
    setter.call(editor, 'Unpublished draft')
    editor.dispatchEvent(new Event('input', { bubbles: true }))
  })
  notice = 'Updated elsewhere'
  await act(async () => {
    await queryClient.invalidateQueries({ queryKey })
  })
  assert.equal(input()?.value, 'Unpublished draft')
  const reset = [...container.querySelectorAll('button')].find(
    (button) => button.textContent === 'Reset'
  )
  assert.ok(reset)
  await act(async () => reset.click())
  await until(() => input()?.value === notice, 'reset restores the new notice')
  assert.equal(requests.filter((request) => request.method !== 'get').length, 0)
})

test('native navigation capability mounts the real editor and saves retained extension fields', async () => {
  activeTestSection = 'header-navigation'
  let navigation = JSON.stringify({ home: true, extension: { custom: 42 } })
  read = async (config) =>
    response(config, 200, {
      success: true,
      capabilities: {
        read_only: false,
        partial: true,
        writable_keys: ['HeaderNavModules'],
      },
      data: [{ key: 'HeaderNavModules', value: navigation }],
    })
  write = async (config) => {
    const body = JSON.parse(String(config.data))
    assert.deepEqual(Object.keys(body), ['value'])
    const value = JSON.parse(body.value)
    assert.equal(value.home, false)
    assert.deepEqual(value.extension, { custom: 42 })
    navigation = body.value
    navigationValue = navigation
    return response(config, 200, {
      success: true,
      message: '',
      data: { value: navigation, revision: 1 },
    })
  }
  await renderPage(false)
  await until(
    () => container.querySelector('[role="switch"]') !== null,
    'native navigation editor renders'
  )
  const home = container.querySelector<HTMLButtonElement>('[role="switch"]')
  assert.ok(home)
  await act(async () => home.click())
  await renderPage(false)
  assert.equal(home.getAttribute('aria-checked'), 'false')
  const saveNavigation = [...container.querySelectorAll('button')].find(
    (button) => button.textContent?.includes('Save navigation')
  )
  assert.ok(saveNavigation)
  await act(async () => saveNavigation.click())
  await until(
    () => requests.some((request) => request.method === 'put'),
    'navigation write completes'
  )
  await until(
    () => JSON.parse(navigation).home === false,
    'saved navigation is read back'
  )
  assert.equal(requests.filter((request) => request.method === 'put').length, 1)
  assert.equal(errors.length, 0)
})

test('native currency capability previews the dated quote and saves only on explicit submit', async () => {
  activeTestSection = 'currency'
  let savedRate = ''
  read = async (config) =>
    response(
      config,
      200,
      config.url?.includes('exchange-rate')
        ? {
            success: true,
            message: '',
            data: {
              base_currency: 'USD',
              quote_currency: 'CNY',
              rate: 7.2,
              provider: 'Frankfurter',
              rate_date: '2026-11-06',
              fetched_at: '2026-11-09T00:00:00Z',
            },
          }
        : {
            success: true,
            capabilities: {
              read_only: false,
              partial: true,
              writable_keys: ['USDExchangeRate'],
            },
            data: [{ key: 'USDExchangeRate', value: savedRate }],
          }
    )
  write = async (config) => {
    assert.equal(config.method, 'post')
    assert.equal(config.url, '/api/option/bulk')
    const body = JSON.parse(String(config.data))
    assert.deepEqual(body, { values: { USDExchangeRate: '7.2' } })
    savedRate = body.values.USDExchangeRate
    return response(config, 200, { success: true, saved: true })
  }
  await renderPage(false)
  await until(
    () => container.querySelector('input[name="USDExchangeRate"]') !== null,
    'native currency editor renders'
  )
  assert.equal(
    requests.some((request) => request.url === '/api/site/navigation'),
    false
  )
  const input = container.querySelector<HTMLInputElement>(
    'input[name="USDExchangeRate"]'
  )
  assert.ok(input)
  assert.equal(input.value, '', 'an unset rate stays unknown')
  assert.equal(container.querySelector('[role="switch"]'), null)
  assert.equal(
    container.querySelector<HTMLInputElement>('#credits-per-usd')?.value,
    '500000'
  )
  const sync = container.querySelector<HTMLButtonElement>(
    'button[aria-label="Sync USD exchange rate"]'
  )
  assert.ok(sync)
  await act(async () => sync.click())
  await until(
    () => input.value === '7.2',
    'the fetched rate becomes an unsaved draft'
  )
  assert.match(container.textContent ?? '', /Frankfurter · 2026-11-06/)
  assert.equal(savedRate, '')
  assert.ok(requests.every((request) => request.method === 'get'))
  const form = container.querySelector('form')
  assert.ok(form)
  await act(async () =>
    form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
  )
  await until(() => savedRate === '7.2', 'explicit save persists the rate')
  assert.equal(postRequests().length, 1)
  assert.equal(errors.length, 0)
})

test('a provider HTTP failure preserves the saved rate and shows its reason', async () => {
  activeTestSection = 'currency'
  read = async (config) => {
    if (config.url?.includes('exchange-rate')) {
      throw new AxiosError(
        'Request failed with status code 502',
        'ERR_BAD_RESPONSE',
        config,
        undefined,
        response(config, 502, {
          success: false,
          message: 'Reference rate provider unavailable',
        })
      )
    }
    return response(config, 200, {
      success: true,
      capabilities: {
        read_only: false,
        partial: true,
        writable_keys: ['USDExchangeRate'],
      },
      data: [{ key: 'USDExchangeRate', value: '7.1' }],
    })
  }
  await renderPage(false)
  await until(
    () => container.querySelector('input[name="USDExchangeRate"]') !== null,
    'native currency editor renders'
  )
  const sync = container.querySelector<HTMLButtonElement>(
    'button[aria-label="Sync USD exchange rate"]'
  )
  assert.ok(sync)
  await act(async () => sync.click())
  await until(() => errors.length > 0, 'the provider error is shown')
  assert.equal(errors[0]?.message, 'Reference rate provider unavailable')
  assert.equal(
    container.querySelector<HTMLInputElement>('input[name="USDExchangeRate"]')
      ?.value,
    '7.1'
  )
  assert.ok(requests.every((request) => request.method === 'get'))
})

test('a full settings response keeps its editors after navigation is merged', async () => {
  await renderPage(false)
  await until(
    () => container.querySelector('form') !== null,
    'a full backend response must keep the existing settings form'
  )
  assert.equal(
    queryClient.getQueryData<{ capabilities?: unknown }>(queryKey)
      ?.capabilities,
    undefined
  )
  await edit('Editable full settings')
  await save()
  await until(() => postRequests().length === 1, 'the full settings form saves')
  assert.deepEqual(postRequests()[0]?.values, {
    AssistantPersona: 'Editable full settings',
  })
})

const systemInfoDefaults = {
  SystemName: 'Saved site',
  ServerAddress: 'https://console.example.test',
  Logo: 'https://console.example.test/saved.svg',
  Footer: '',
  HomePageContent: '',
}

function loadedSystemInfo(values: typeof systemInfoDefaults) {
  return {
    success: true,
    message: '',
    data: Object.entries(values).map(([key, value]) => ({ key, value })),
  }
}

async function renderSystemInfo() {
  activeTestSection = 'system-info'
  captureSubmission = true
  queryClient.setQueryData(queryKey, loadedSystemInfo(systemInfoDefaults))
  await act(async () => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <SettingsPage
            routePath='/system-settings/site/$section'
            defaultSettings={systemInfoDefaults}
            defaultSection='system-info'
            getSectionMeta={() => ({ titleKey: 'System Information' })}
            getSectionContent={(_section, settings) => (
              <SystemInfoSection defaultValues={{ ...settings, legal: {} }} />
            )}
          />
        </I18nextProvider>
      </QueryClientProvider>
    )
  })
}

function systemInfoInput(name: 'SystemName' | 'Logo') {
  const input = container.querySelector<HTMLInputElement>(
    `input[name="${name}"]`
  )
  assert.ok(input, `${name} must be an actual editable field`)
  return input
}

async function editSystemInfo(name: 'SystemName' | 'Logo', value: string) {
  const input = systemInfoInput(name)
  await act(async () => {
    const setter = Object.getOwnPropertyDescriptor(
      domWindow.HTMLInputElement.prototype,
      'value'
    )?.set
    assert.ok(setter)
    setter.call(input, value)
    input.dispatchEvent(new Event('input', { bubbles: true }))
  })
  assert.equal(input.value, value)
  assert.match(container.textContent ?? '', /Unsaved changes/)
}

async function submitSystemInfo() {
  const form = container.querySelector('form')
  assert.ok(form)
  await act(async () => {
    form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
  })
}

function optionWrites() {
  return requests.filter((request) => request.method !== 'get')
}

function saveSystemInfo(server: typeof systemInfoDefaults): AxiosAdapter {
  return async (config) => {
    const body = JSON.parse(String(config.data))
    if (config.method === 'post' && config.url === '/api/option/bulk') {
      Object.assign(server, body.values)
    } else if (config.method === 'put' && config.url === '/api/option/') {
      Object.assign(server, { [body.key]: body.value })
    } else {
      assert.fail('system information must use the options API')
    }
    return response(config, 200, { success: true, saved: true })
  }
}

test('system information saves both changed fields in one batch before a delayed refresh', async () => {
  const server = { ...systemInfoDefaults }
  let releaseRefresh!: () => void
  const refresh = new Promise<void>((resolve) => {
    releaseRefresh = resolve
  })
  read = async (config) => {
    await refresh
    return response(config, 200, loadedSystemInfo(server))
  }
  write = saveSystemInfo(server)
  await renderSystemInfo()
  await editSystemInfo('SystemName', 'Accepted site')
  await editSystemInfo('Logo', 'https://console.example.test/accepted.svg')
  try {
    await submitSystemInfo()
    await until(
      () => submissionOutcome !== 'pending',
      'the write must settle independently of its refresh'
    )
    assert.deepEqual(
      optionWrites().map(({ method, url, values }) => ({
        method,
        url,
        values,
      })),
      [
        {
          method: 'post',
          url: '/api/option/bulk',
          values: {
            SystemName: 'Accepted site',
            Logo: 'https://console.example.test/accepted.svg',
          },
        },
      ]
    )
    assert.equal(submissionOutcome, 'saved')
    assert.equal(server.SystemName, 'Accepted site')
    assert.equal(server.Logo, 'https://console.example.test/accepted.svg')
    assert.equal(queryClient.getQueryState(queryKey)?.fetchStatus, 'fetching')
    assert.doesNotMatch(container.textContent ?? '', /Unsaved changes/)
    assert.equal(errors.length, 0)
    assert.equal(successes.length, 1)
  } finally {
    await act(async () => releaseRefresh())
  }
})

test('system information acknowledges the whole batch when refresh fails and does not replay it', async () => {
  const server = { ...systemInfoDefaults }
  let releaseRefresh!: () => void
  const refresh = new Promise<void>((resolve) => {
    releaseRefresh = resolve
  })
  read = async (config) => {
    await refresh
    throw transportFailure(config)
  }
  write = saveSystemInfo(server)
  await renderSystemInfo()
  await editSystemInfo('SystemName', 'Accepted site')
  await editSystemInfo('Logo', 'https://console.example.test/accepted.svg')
  try {
    await submitSystemInfo()
    await until(() => submissionOutcome !== 'pending', 'the write must settle')
    assert.equal(submissionOutcome, 'saved')
    assert.equal(optionWrites().length, 1)
    assert.deepEqual(postRequests()[0]?.values, {
      SystemName: 'Accepted site',
      Logo: 'https://console.example.test/accepted.svg',
    })
    await act(async () => releaseRefresh())
    await until(
      () => warnings.length === 1,
      'refresh failure has a separate warning'
    )
    assert.equal(errors.length, 0)
    assert.equal(successes.length, 1)
    assert.equal(systemInfoInput('SystemName').value, server.SystemName)
    assert.equal(systemInfoInput('Logo').value, server.Logo)
    assert.doesNotMatch(container.textContent ?? '', /Unsaved changes/)
    await submitSystemInfo()
    assert.equal(
      optionWrites().length,
      1,
      'an unchanged form must not repeat an acknowledged write'
    )
  } finally {
    await act(async () => releaseRefresh())
  }
})

for (const failure of ['HTTP 503', 'business failure'] as const) {
  test(`system information preserves every draft after a ${failure} rejects its batch`, async () => {
    const server = { ...systemInfoDefaults }
    read = async (config) => response(config, 200, loadedSystemInfo(server))
    write = async (config) => {
      if (failure === 'HTTP 503') throw transportFailure(config)
      return response(config, 200, { success: false, message: unavailable })
    }
    await renderSystemInfo()
    await editSystemInfo('SystemName', 'Keep this site')
    await editSystemInfo('Logo', 'https://console.example.test/keep.svg')
    await submitSystemInfo()
    await until(
      () => submissionOutcome === 'rejected',
      'the rejected batch must not acknowledge any field'
    )
    assert.deepEqual(
      postRequests().map(({ values }) => values),
      [
        {
          SystemName: 'Keep this site',
          Logo: 'https://console.example.test/keep.svg',
        },
      ]
    )
    assert.equal(optionWrites().length, 1)
    assert.deepEqual(server, systemInfoDefaults)
    assert.equal(systemInfoInput('SystemName').value, 'Keep this site')
    assert.equal(
      systemInfoInput('Logo').value,
      'https://console.example.test/keep.svg'
    )
    assert.match(container.textContent ?? '', /Unsaved changes/)
    assert.equal(errors.length, 1)
    assert.equal(errors[0]?.message, unavailable)
    assert.equal(successes.length, 0)
    assert.equal(warnings.length, 0)
    assert.equal(requests.filter(({ method }) => method === 'get').length, 0)
  })
}

test('system information retains edits made while a multi-field batch is saving', async () => {
  const server = { ...systemInfoDefaults }
  let accept!: () => void
  const pending = new Promise<void>((resolve) => {
    accept = resolve
  })
  read = async (config) => response(config, 200, loadedSystemInfo(server))
  const persist = saveSystemInfo(server)
  write = async (config) => {
    if (optionWrites().length === 1) await pending
    return persist(config)
  }
  await renderSystemInfo()
  await editSystemInfo('SystemName', 'First site')
  await editSystemInfo('Logo', 'https://console.example.test/accepted.svg')
  try {
    await submitSystemInfo()
    await until(
      () => optionWrites().length === 1,
      'the first batch is in flight'
    )
    await editSystemInfo('SystemName', 'Later site')
    await act(async () => accept())
    await until(
      () =>
        submissionOutcome !== 'pending' &&
        queryClient.getQueryState(queryKey)?.fetchStatus === 'idle',
      'the first save and read-back settle'
    )
    assert.equal(submissionOutcome, 'saved')
    assert.equal(systemInfoInput('SystemName').value, 'Later site')
    assert.equal(
      systemInfoInput('Logo').value,
      'https://console.example.test/accepted.svg'
    )
    assert.match(container.textContent ?? '', /Unsaved changes/)
    assert.equal(server.SystemName, 'First site')
    await submitSystemInfo()
    await until(
      () => submissionOutcome === 'saved',
      'the second explicit save accepts the later edit'
    )
    assert.deepEqual(
      postRequests().map(({ values }) => values),
      [
        {
          SystemName: 'First site',
          Logo: 'https://console.example.test/accepted.svg',
        },
        { SystemName: 'Later site' },
      ]
    )
    assert.equal(server.SystemName, 'Later site')
    assert.doesNotMatch(container.textContent ?? '', /Unsaved changes/)
    assert.equal(errors.length, 0)
  } finally {
    await act(async () => accept())
  }
})

type DraftValues = { title: string; address: string }
type DraftSave = (
  values: DraftValues,
  changed: Record<string, unknown>
) => Promise<void>

function SettingsFormHarness({
  values,
  onSave,
}: {
  values: DraftValues
  onSave: DraftSave
}) {
  const { form, handleSubmit, handleReset, isDirty, isSubmitting } =
    useSettingsForm<DraftValues>({
      defaultValues: values,
      onSubmit: onSave,
    })
  return (
    <form onSubmit={(event) => void handleSubmit(event).catch(() => {})}>
      <Controller
        control={form.control}
        name='title'
        render={({ field }) => <input aria-label='Draft title' {...field} />}
      />
      <Controller
        control={form.control}
        name='address'
        render={({ field }) => <input aria-label='Draft address' {...field} />}
      />
      <button type='submit'>Save</button>
      <button type='button' onClick={handleReset}>
        Reset
      </button>
      <output data-testid='dirty'>{isDirty ? 'dirty' : 'clean'}</output>
      <output data-testid='saving'>{isSubmitting ? 'saving' : 'idle'}</output>
    </form>
  )
}

async function renderForm(values: DraftValues, onSave: DraftSave) {
  await act(async () => {
    root.render(
      <I18nextProvider i18n={i18n}>
        <SettingsFormHarness values={values} onSave={onSave} />
      </I18nextProvider>
    )
  })
}

test('settings refresh keeps dirty fields, updates untouched fields, and resets to the new baseline', async () => {
  const onSave: DraftSave = async () => {}
  await renderForm(
    { title: 'Saved title', address: 'saved.example.test' },
    onSave
  )
  await edit('Unsaved title')
  await renderForm(
    { title: 'Server title', address: 'new.example.test' },
    onSave
  )
  assert.equal(
    container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
      ?.value,
    'Unsaved title'
  )
  assert.equal(
    container.querySelector<HTMLInputElement>('[aria-label="Draft address"]')
      ?.value,
    'new.example.test'
  )
  const reset = container.querySelector<HTMLButtonElement>(
    'button[type="button"]'
  )
  assert.ok(reset)
  await act(async () => reset.click())
  assert.equal(
    container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
      ?.value,
    'Server title'
  )
  assert.equal(
    container.querySelector('[data-testid="dirty"]')?.textContent,
    'clean'
  )
})

test('a successful settings save survives unchanged cached defaults and becomes the reset baseline', async () => {
  const writes: Record<string, unknown>[] = []
  const onSave: DraftSave = async (_values, changed) => {
    writes.push(changed)
  }
  const values = { title: 'Saved title', address: 'saved.example.test' }
  await renderForm(values, onSave)
  await edit('Accepted title')
  await save()
  await until(
    () =>
      container.querySelector('[data-testid="dirty"]')?.textContent === 'clean',
    'acknowledged fields become clean'
  )
  await renderForm({ ...values }, onSave)
  assert.equal(
    container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
      ?.value,
    'Accepted title'
  )
  await edit('Another draft')
  const reset = container.querySelector<HTMLButtonElement>(
    'button[type="button"]'
  )
  assert.ok(reset)
  await act(async () => reset.click())
  assert.equal(
    container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
      ?.value,
    'Accepted title'
  )
  assert.deepEqual(writes, [{ title: 'Accepted title' }])
})

test('settings edits made during a save remain dirty for the next explicit save', async () => {
  let accept!: () => void
  const pending = new Promise<void>((resolve) => {
    accept = resolve
  })
  const writes: Record<string, unknown>[] = []
  const onSave: DraftSave = async (_values, changed) => {
    writes.push(changed)
    if (writes.length === 1) await pending
  }
  await renderForm(
    { title: 'Saved title', address: 'saved.example.test' },
    onSave
  )
  await edit('First title')
  await save()
  await until(() => writes.length === 1, 'the first save is in flight')
  await edit('Second title')
  await act(async () => accept())
  await until(
    () =>
      container.querySelector('[data-testid="saving"]')?.textContent === 'idle',
    'the first save settles'
  )
  assert.equal(
    container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
      ?.value,
    'Second title'
  )
  assert.equal(
    container.querySelector('[data-testid="dirty"]')?.textContent,
    'dirty'
  )
  await save()
  await until(
    () =>
      container.querySelector('[data-testid="dirty"]')?.textContent === 'clean',
    'the second explicit save accepts the remaining draft'
  )
  assert.deepEqual(writes, [
    { title: 'First title' },
    { title: 'Second title' },
  ])
})
