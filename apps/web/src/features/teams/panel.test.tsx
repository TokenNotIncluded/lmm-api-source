/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import { Window } from 'happy-dom'

const dom = new Window({ url: 'https://console.example.test/' })
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'HTMLButtonElement',
  'HTMLInputElement',
  'Node',
  'Element',
  'Event',
  'MouseEvent',
  'KeyboardEvent',
  'MutationObserver',
  'ResizeObserver',
  'getComputedStyle',
  'requestAnimationFrame',
  'cancelAnimationFrame',
] as const) {
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: dom[key],
  })
}
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })
Object.defineProperty(globalThis, 'scrollTo', {
  configurable: true,
  value: () => {},
})
const { installSupportedAuthBrowser } =
  await import('@/test-support/supported-auth-browser')
installSupportedAuthBrowser({ window: dom })
const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { QueryClient, QueryClientProvider } =
  await import('@tanstack/react-query')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { applyAuthBundle } = await import('@/lib/auth-session')
const { api } = await import('@/lib/api')
const { useAuthStore } = await import('@/stores/auth-store')
const { TeamsPanel } = await import('./panel')
const i18n = createInstance()
await i18n.use(initReactI18next).init({ lng: 'en', resources: {} })
after(() => dom.close())

type Role = 'owner' | 'admin' | 'member'
type Scenario = {
  role?: Role
  availability?: boolean | '404'
  conflict?: string
  budget?: number
  creator?: number
}
const userId = 501
const owner = 503
let sessionSequence = 0
const limitMessage = 'You have already created a team.'
const tick = () => new Promise<void>((resolve) => setTimeout(resolve, 10))
const settle = async (f: () => void = () => {}) => {
  await act(async () => {
    f()
    await tick()
  })
  await act(tick)
}
function button(label: string, container: ParentNode = document) {
  return Array.from(
    container.querySelectorAll<HTMLButtonElement>('button')
  ).find((el) => el.textContent?.trim() === label)
}
function assertButton(label: string, container: ParentNode = document) {
  const found = button(label, container)
  assert.ok(found, 'Missing button: ' + label)
  return found
}
async function mount(s: Scenario, body: (requests: string[]) => Promise<void>) {
  const previousAuth = useAuthStore.getState().auth
  const adapter = api.defaults.adapter
  const requests: string[] = []
  let role: Role | undefined = s.role
  let workingName = 'Synthetic Team'
  function reject(status: number, code: string): never {
    throw Object.assign(new Error('synthetic server response'), {
      response: { status, data: { error: { code } } },
    })
  }
  api.defaults.adapter = async (cfg) => {
    const u = cfg.url!
    const m = cfg.method!.toUpperCase()
    const key = m + ' ' + u
    requests.push(key)
    let data: unknown
    let status = 200
    const actor = role === 'owner' ? userId : owner
    const common = { user_id: userId, can_spend: false, membership_version: 1 }
    const invite = {
      id: 50,
      team_id: 101,
      recipient_user_id: 520,
      role: 'admin',
      can_spend: false,
      status: 'pending',
      expires_at: 2000000000,
    }
    if (key === 'GET /core/v1/teams/creation-status') {
      if (s.availability === '404') reject(404, 'not_found')
      data = { can_create: s.availability ?? true }
    } else if (key === 'GET /core/v1/teams?after=0') {
      data = role
        ? [
            {
              id: 101,
              account_id: 201,
              created_by_user_id: s.creator ?? owner,
              name: workingName,
              version: 1,
              role,
              can_spend: role === 'owner',
              membership_version: role === 'owner' ? 0 : 1,
            },
          ]
        : []
    } else if (key === 'GET /core/v1/invites?after=0') {
      data = []
    } else if (key === 'POST /core/v1/teams') {
      if (s.conflict) reject(409, s.conflict)
      workingName = JSON.parse(String(cfg.data)).name
      role = 'owner'
      data = { id: 101 }
      status = 201
    } else if (key === 'GET /core/v1/teams/101/members?after=0') {
      data = [
        {
          ...common,
          user_id: actor,
          role: 'owner',
          can_spend: true,
          membership_version: 0,
        },
        { ...common, user_id: 601, role: 'member' },
        ...(role !== 'owner' ? [{ ...common, role }] : []),
      ]
    } else if (key === 'POST /core/v1/teams/101/invites') {
      assert.deepEqual(JSON.parse(String(cfg.data)), {
        recipient_user_id: 630,
        role: 'member',
        can_spend: false,
        ttl_seconds: 86400,
      })
      status = 201
      data = { id: 55, secret: 'synthetic-invitation' }
    } else if (key === 'PATCH /core/v1/teams/101') {
      assert.deepEqual(JSON.parse(String(cfg.data)), {
        name: 'New name',
        expected_version: 1,
      })
      workingName = 'New name'
      status = 204
      data = ''
    } else if (key === 'GET /core/v1/teams/101/invites?after=0') {
      data = [
        invite,
        { ...invite, id: 51, recipient_user_id: 521, role: 'member' },
      ]
    } else if (key === 'GET /core/v1/teams/101/keys?after=0') {
      data = []
    } else if (key === 'GET /core/v1/teams/101/budgets') {
      if ((s.budget ?? 404) !== 200) reject(s.budget ?? 404, 'synthetic')
      data = { version: 1, items: [] }
    } else {
      throw new Error('Unexpected synthetic request: ' + key)
    }
    return { config: cfg, data, headers: {}, status, statusText: 'test' }
  }
  const session = 'team-test-' + ++sessionSequence
  applyAuthBundle(
    {
      access_token: 'synthetic-team-key',
      token_type: 'Bearer',
      access_expires_at: 2200000000,
      user: { id: userId, role: 1, username: 'synthetic-member' },
      session: {
        sid: session,
        current: true,
        login_method: 'password',
        ip: '127.0.0.1',
        user_agent: 'test',
        created_at: 1,
        last_active_at: 1,
        expires_at: 2200000000,
      },
    },
    false
  )
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 } },
  })
  const host = document.body.appendChild(document.createElement('div'))
  const root = createRoot(host)
  try {
    await settle(() =>
      root.render(
        <I18nextProvider i18n={i18n}>
          <QueryClientProvider client={queryClient}>
            <TeamsPanel />
          </QueryClientProvider>
        </I18nextProvider>
      )
    )
    await body(requests)
  } finally {
    await act(async () => {
      root.unmount()
      queryClient.clear()
    })
    host.remove()
    api.defaults.adapter = adapter
    useAuthStore.setState({ auth: previousAuth })
  }
}

async function submitNewTeam() {
  await settle(() => assertButton('Create team').click())
  const dialog = document.querySelector('[role=dialog]')
  assert.ok(dialog)
  assert.match(dialog.textContent ?? '', /one team in total/)
  const input = dialog.querySelector('input')
  assert.ok(input)
  await settle(() => {
    Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      'value'
    )!.set!.call(input, 'Synthetic Name')
    input.dispatchEvent(new Event('input', { bubbles: true }))
  })
  const create = assertButton('Create team', dialog)
  assert.ok(!create.disabled)
  await settle(() => create.click())
}

test('lifetime slot is explained and disabled even with no visible teams; list and invitations remain usable', async () => {
  await mount({ availability: false }, async (requests) => {
    const create = assertButton('Create team')
    assert.ok(create.disabled)
    assert.match(document.body.textContent ?? '', /already created a team/)
    assert.match(document.body.textContent ?? '', /No teams yet/)
    assert.match(document.body.textContent ?? '', /Invitations/)
    await settle(() => create.click())
    assert.ok(!requests.includes('POST /core/v1/teams'))
  })
})

for (const [name, s, expected] of [
  ['old status route', { availability: '404' }, 'Synthetic Name'],
  [
    'concurrent lifetime conflict',
    { conflict: 'team_creation_limit_reached' },
    limitMessage,
  ],
  [
    'unclassified old conflict',
    { conflict: 'identity_conflict', availability: '404' },
    'The server declined to create this team.',
  ],
] as const) {
  test('create dialog: ' + name, async () => {
    await mount(s, async (requests) => {
      await submitNewTeam()
      assert.ok(document.body.textContent?.includes(expected))
      assert.doesNotMatch(document.body.textContent ?? '', /Reload the page/)
      assert.equal(
        requests.filter((key) => key === 'POST /core/v1/teams').length,
        1
      )
      if (name === 'concurrent lifetime conflict') {
        assert.ok(
          assertButton('Create team', document.querySelector('[role=dialog]')!)
            .disabled
        )
      }
      if (name === 'old status route') {
        assert.ok(assertButton('Create team').disabled)
        assert.equal(document.querySelector('[role=dialog]'), null)
      }
    })
  })
}

for (const role of ['owner', 'admin', 'member'] as const) {
  test('visible team controls follow ' + role + ' authority', async () => {
    await mount({ role }, async (requests) => {
      await settle()
      assert.equal(Boolean(button('Settings')), role !== 'member')
      assert.equal(Boolean(button('Invite member')), role !== 'member')
      assert.equal(Boolean(button('Transfer ownership')), role === 'owner')
      assert.equal(Boolean(button('Leave team')), role !== 'owner')
      assert.equal(
        Array.from(document.querySelectorAll('button')).filter(
          (x) => x.textContent?.trim() === 'Withdraw'
        ).length,
        role === 'owner' ? 2 : role === 'admin' ? 1 : 0
      )
      assert.equal(
        requests.includes('GET /core/v1/teams/101/invites?after=0'),
        role !== 'member'
      )
      if (role !== 'member') {
        const recipient =
          document.querySelector<HTMLInputElement>('#invite-user')!
        await settle(() => {
          Object.getOwnPropertyDescriptor(
            HTMLInputElement.prototype,
            'value'
          )!.set!.call(recipient, '630')
          recipient.dispatchEvent(new Event('input', { bubbles: true }))
        })
        const submit = assertButton('Invite member', recipient.closest('form')!)
        assert.equal(submit.type, 'submit')
        await settle(() => submit.click())
        assert.equal(
          requests.filter((x) => x === 'POST /core/v1/teams/101/invites')
            .length,
          1
        )
        assert.equal(recipient.value, '')
      }
      await settle(() => assertButton('API keys').click())
      assert.equal(Boolean(button('Create API key')), role === 'owner')
      if (role !== 'member') {
        await settle(() => assertButton('Settings').click())
        assert.ok(document.querySelector('input#team-name'))
        assert.equal(Boolean(button('Close team')), role === 'owner')
        const input =
          document.querySelector<HTMLInputElement>('input#team-name')!
        await settle(() => {
          Object.getOwnPropertyDescriptor(
            HTMLInputElement.prototype,
            'value'
          )!.set!.call(input, 'New name')
          input.dispatchEvent(new Event('input', { bubbles: true }))
        })
        const save = assertButton('Save', input.closest('form')!)
        assert.equal(save.type, 'submit')
        assert.ok(!save.disabled)
        await settle(() => save.click())
        const confirm = document.querySelector('[role=dialog]')
        assert.ok(confirm)
        assert.match(
          confirm.textContent ?? '',
          /invalidates existing team keys/
        )
        assert.ok(!requests.some((x) => x.startsWith('PATCH ')))
        await settle(() => assertButton('Cancel', confirm).click())
        assert.ok(!requests.some((x) => x.startsWith('PATCH ')))
        await settle(() => save.click())
        await settle(() =>
          assertButton(
            'Confirm',
            document.querySelector('[role=dialog]')!
          ).click()
        )
        assert.equal(
          requests.filter((x) => x === 'PATCH /core/v1/teams/101').length,
          1
        )
        assert.ok(document.body.textContent?.includes('New name'))
      }
    })
  })
}

for (const [status, text] of [
  [404, 'Spending limits are unavailable here'],
  [403, 'Could not load spending limits'],
  [200, 'No spending limits'],
] as const) {
  test(
    'budget read ' + status + ' stays distinct and never writes',
    async () => {
      await mount({ role: 'owner', budget: status }, async (requests) => {
        await settle(() => assertButton('Spending limits').click())
        assert.ok(document.body.textContent?.includes(text))
        assert.equal(
          Boolean(
            button('Add spending limit') &&
            !button('Add spending limit')!.disabled
          ),
          status === 200
        )
        assert.ok(!requests.some((x) => x.startsWith('PUT ')))
      })
    }
  )
}
