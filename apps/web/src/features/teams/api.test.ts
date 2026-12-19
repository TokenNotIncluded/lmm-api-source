/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { afterEach, test } from 'node:test'

import { AxiosError, getAdapter } from 'axios'

import { api } from '@/lib/api'
import {
  applyAuthBundle,
  setDevelopmentAuthRefreshAdapter,
} from '@/lib/auth-session'
import { useAuthStore } from '@/stores/auth-store'
import { installSupportedAuthBrowser } from '@/test-support/supported-auth-browser'

import {
  createTeam,
  issueTeamKey,
  listTeams,
  removeMember,
  respondToInvite,
  TeamFailure,
  updateMember,
  type Invitation,
  type TeamScope,
} from './api'

// Normal supported browser; install after this fixture replaces its globals.
installSupportedAuthBrowser()

const adapter = api.defaults.adapter
const refreshAdapter = getAdapter(adapter)
const previousAuth = useAuthStore.getState().auth
const scope: TeamScope = { userId: 501, sessionId: 'synthetic-team-session' }
function login(sid = scope.sessionId, expiresAt = 2000000000) {
  applyAuthBundle(
    {
      access_token: 'synthetic-team-bearer',
      token_type: 'Bearer',
      access_expires_at: expiresAt,
      user: { id: scope.userId, role: 1, username: 'synthetic-member' },
      session: {
        sid,
        current: true,
        login_method: 'password',
        ip: '127.0.0.1',
        user_agent: 'synthetic',
        created_at: 1,
        last_active_at: 1,
        expires_at: 2000000000,
      },
    },
    false
  )
}
afterEach(() => {
  api.defaults.adapter = adapter
  setDevelopmentAuthRefreshAdapter(refreshAdapter)
  useAuthStore.setState({ auth: previousAuth })
})

test('team reads require the current session and reject incompatible or unsafe DTOs', async () => {
  login()
  for (const data of [
    { success: true, data: [] },
    [
      {
        id: Number.MAX_SAFE_INTEGER + 1,
        account_id: 1,
        created_by_user_id: 1,
        version: 1,
        name: 'Team',
        role: 'owner',
        membership_version: 0,
        can_spend: true,
      },
    ],
  ]) {
    api.defaults.adapter = async (config) => ({
      config,
      data,
      headers: {},
      status: 200,
      statusText: 'OK',
    })
    await assert.rejects(
      listTeams(scope),
      (error) => error instanceof TeamFailure && error.kind === 'unavailable'
    )
  }
  let calls = 0
  api.defaults.adapter = async (config) => {
    calls++
    assert.equal(config.url, '/core/v1/teams?after=0')
    assert.deepEqual(config.authScope, scope)
    login('replacement-team-session')
    return { config, data: [], headers: {}, status: 200, statusText: 'OK' }
  }
  await assert.rejects(listTeams(scope), /session_changed/)
  await assert.rejects(listTeams(scope), /session_changed/)
  assert.equal(calls, 1)
})

test('member writes bind the selected membership generation without replay', async () => {
  login()
  const member = {
    user_id: 502,
    role: 'member' as const,
    can_spend: true,
    membership_version: 9,
  }
  const seen: string[] = []
  api.defaults.adapter = async (config) => {
    seen.push(`${config.method} ${config.url}`)
    assert.deepEqual(config.authScope, scope)
    if (config.method === 'patch') {
      assert.deepEqual(JSON.parse(String(config.data)), {
        role: 'admin',
        can_spend: false,
        expected_version: 9,
      })
    }
    throw Object.assign(new Error('stale membership'), {
      response: { status: 409 },
    })
  }
  await assert.rejects(
    updateMember(scope, 101, member, 'admin', false),
    /conflict/
  )
  await assert.rejects(removeMember(scope, 101, member), /conflict/)
  assert.deepEqual(seen, [
    'patch /core/v1/teams/101/members/502',
    'delete /core/v1/teams/101/members/502?version=9',
  ])
})

test('team key issuance charges only the selected team and returns a one-time secret', async () => {
  login()
  api.defaults.adapter = async (config) => {
    assert.equal(config.url, '/core/v1/keys')
    assert.deepEqual(JSON.parse(String(config.data)), {
      owner: { kind: 'team', id: 101 },
      ttl_seconds: 2592000,
      funding_policy: {
        version: 1,
        account_order: [{ kind: 'team', id: 101 }],
      },
    })
    return {
      config,
      data: { id: 702, secret: 'synthetic-never-live-key' },
      headers: {},
      status: 201,
      statusText: 'Created',
    }
  }
  assert.equal(
    (await issueTeamKey(scope, 101)).secret,
    'synthetic-never-live-key'
  )
})

test('invitation acceptance verifies the returned team, and empty mutations require 204', async () => {
  login()
  const invitation: Invitation = {
    id: 301,
    team_id: 101,
    recipient_user_id: 501,
    role: 'member',
    can_spend: false,
    status: 'pending',
    expires_at: 2000000000,
  }
  let calls = 0
  api.defaults.adapter = async (config) => {
    calls++
    return {
      config,
      data: config.url?.endsWith('/accept')
        ? { team_id: 999 }
        : { success: true },
      headers: {},
      status: 200,
      statusText: 'OK',
    }
  }
  await assert.rejects(respondToInvite(scope, invitation, 'accept'), /unknown/)
  await assert.rejects(respondToInvite(scope, invitation, 'reject'), /unknown/)
  assert.equal(calls, 2)
})

test('lost create responses and late authentication replacement never report success or retry', async () => {
  login()
  let calls = 0
  api.defaults.adapter = async () => {
    calls++
    throw new Error('response lost')
  }
  await assert.rejects(createTeam(scope), /unknown/)
  assert.equal(calls, 1)
  api.defaults.adapter = async (config) => {
    login('replacement-session-after-write')
    return {
      config,
      data: { id: 101 },
      headers: {},
      status: 201,
      statusText: 'Created',
    }
  }
  await assert.rejects(createTeam(scope), /session_changed/)
})

function refreshedBundle() {
  const auth = useAuthStore.getState().auth
  return {
    access_token: 'refreshed-team-bearer',
    token_type: 'Bearer',
    access_expires_at: 2000000000,
    user: auth.user,
    session: auth.session,
  }
}

for (const method of ['read', 'write']) {
  test(`team ${method} refreshes expired credentials before dispatch`, async () => {
    login(scope.sessionId, 1)
    const order: string[] = []
    setDevelopmentAuthRefreshAdapter(async (config) => {
      order.push('refresh')
      assert.equal(config.headers.get('X-Auth-Session'), scope.sessionId)
      return {
        config,
        data: { success: true, data: refreshedBundle() },
        headers: {},
        status: 200,
        statusText: 'OK',
      }
    })
    api.defaults.adapter = async (config) => {
      order.push('request')
      assert.equal(
        config.headers.get('Authorization'),
        'Bearer refreshed-team-bearer'
      )
      assert.deepEqual(config.authScope, scope)
      return {
        config,
        data: method === 'read' ? [] : { id: 101 },
        headers: {},
        status: method === 'read' ? 200 : 201,
        statusText: 'OK',
      }
    }
    if (method === 'read') await listTeams(scope)
    else await createTeam(scope)
    assert.deepEqual(order, ['refresh', 'request'])
  })

  test(`team ${method} handles 401 without replaying mutations`, async () => {
    login()
    let calls = 0
    let refreshes = 0
    setDevelopmentAuthRefreshAdapter(async (config) => {
      refreshes++
      return {
        config,
        data: { success: true, data: refreshedBundle() },
        headers: {},
        status: 200,
        statusText: 'OK',
      }
    })
    api.defaults.adapter = async (config) => {
      calls++
      if (calls === 1) {
        throw new AxiosError('expired', 'ERR_BAD_REQUEST', config, undefined, {
          config,
          data: {},
          headers: {},
          status: 401,
          statusText: 'Unauthorized',
        })
      }
      assert.equal(
        config.headers.get('Authorization'),
        'Bearer refreshed-team-bearer'
      )
      return { config, data: [], headers: {}, status: 200, statusText: 'OK' }
    }
    if (method === 'read') await listTeams(scope)
    else await assert.rejects(createTeam(scope), /forbidden/)
    assert.equal(calls, method === 'read' ? 2 : 1)
    assert.equal(refreshes, 1)
    assert.equal(
      useAuthStore.getState().auth.accessToken,
      'refreshed-team-bearer'
    )
  })
}

test('team mutation cannot follow a replacement session during refresh', async () => {
  login(scope.sessionId, 1)
  const oldBundle = refreshedBundle()
  let calls = 0
  setDevelopmentAuthRefreshAdapter(async (config) => {
    login('replacement-team-session')
    return {
      config,
      data: { success: true, data: oldBundle },
      headers: {},
      status: 200,
      statusText: 'OK',
    }
  })
  api.defaults.adapter = async (config) => {
    calls++
    return {
      config,
      data: { id: 101 },
      headers: {},
      status: 201,
      statusText: 'Created',
    }
  }
  await assert.rejects(createTeam(scope), /session_changed/)
  assert.equal(calls, 0)
  assert.equal(
    useAuthStore.getState().auth.session?.sid,
    'replacement-team-session'
  )
})

test('named team creation sends the trimmed name in the create operation', async () => {
  login()
  api.defaults.adapter = async (config) => {
    assert.equal(config.url, '/core/v1/teams')
    assert.deepEqual(JSON.parse(String(config.data)), {
      name: 'Research studio',
    })
    return {
      config,
      data: { id: 101 },
      headers: {},
      status: 201,
      statusText: 'Created',
    }
  }
  assert.equal((await createTeam(scope, '  Research studio  ')).id, 101)
})

const budgetFixture = {
  id: '61',
  scope: 'account' as const,
  account_id: 201,
  user_id: null,
  issuer_user_id: scope.userId,
  period: 'month' as const,
  revision: 2,
  unlimited: false as const,
  limit_credits: '9007199254740993',
  consumed_credits: '100',
  reserved_credits: '50',
  remaining_credits: '9007199254740843',
  window_start: 1793491200,
  window_end: 1796083200,
  can_edit: true,
}

test('budget saves preserve exact integer credits and the reviewed revision', async () => {
  const { saveBudget, budgetProgress, validCreditLimit } =
    await import('./budget-api')
  login()
  let calls = 0
  api.defaults.adapter = async (config) => {
    calls++
    assert.equal(config.url, '/core/v1/teams/101/budgets')
    assert.equal(config.method, 'put')
    assert.deepEqual(JSON.parse(String(config.data)), {
      scope: 'account',
      period: 'month',
      limit_credits: '9007199254740993',
      expected_revision: 1,
    })
    return {
      config,
      data: budgetFixture,
      headers: {},
      status: 200,
      statusText: 'OK',
    }
  }
  assert.equal(
    (
      await saveBudget(
        scope,
        {
          scope: 'account',
          period: 'month',
          limit_credits: '9007199254740993',
          expected_revision: 1,
        },
        101
      )
    ).limit_credits,
    '9007199254740993'
  )
  assert.equal(calls, 1)
  assert.equal(
    budgetProgress({
      ...budgetFixture,
      limit_credits: '0',
      remaining_credits: '0',
    }),
    100
  )
  assert.equal(
    budgetProgress({
      ...budgetFixture,
      limit_credits: '200',
      remaining_credits: '50',
    }),
    75
  )
  for (const value of ['-1', '1.5', '1e3', '01', '9223372036854775808']) {
    assert.equal(validCreditLimit(value), false)
  }
  assert.equal(validCreditLimit('0'), true)
})

test('budget reads reject numeric money and cross-user personal budgets', async () => {
  const { listBudgets } = await import('./budget-api')
  login()
  for (const item of [
    {
      ...budgetFixture,
      scope: 'self',
      account_id: null,
      user_id: scope.userId,
      limit_credits: 100,
    },
    {
      ...budgetFixture,
      scope: 'self',
      account_id: null,
      user_id: scope.userId + 1,
    },
  ]) {
    api.defaults.adapter = async (config) => ({
      config,
      data: { version: 1, items: [item] },
      headers: {},
      status: 200,
      statusText: 'OK',
    })
    await assert.rejects(listBudgets(scope), /unavailable/)
  }
})

test('stale budgets and lost write responses do not replay writes', async () => {
  const { saveBudget } = await import('./budget-api')
  login()
  let calls = 0
  const draft = {
    scope: 'self' as const,
    period: 'day' as const,
    limit_credits: '0',
    expected_revision: null,
  }
  api.defaults.adapter = async (config) => {
    calls++
    assert.deepEqual(JSON.parse(String(config.data)), {
      period: 'day',
      limit_credits: '0',
      expected_revision: null,
    })
    throw Object.assign(new Error('stale budget'), {
      response: { status: 409 },
    })
  }
  await assert.rejects(saveBudget(scope, draft), /conflict/)
  assert.equal(calls, 1)
  api.defaults.adapter = async () => {
    calls++
    throw new Error('response lost')
  }
  await assert.rejects(saveBudget(scope, draft), /unknown/)
  assert.equal(calls, 2)
})

test('unlimited budgets retain exact aggregate usage without reporting a zero balance', async () => {
  const { listBudgets, budgetProgress, budgetSchema } =
    await import('./budget-api')
  login()
  const item = {
    ...budgetFixture,
    unlimited: true as const,
    consumed_credits: '18446744073709551614',
    reserved_credits: '9223372036854775808',
    remaining_credits: null,
  }
  api.defaults.adapter = async (config) => ({
    config,
    data: { version: 1, items: [item] },
    headers: {},
    status: 200,
    statusText: 'OK',
  })
  const page = await listBudgets(scope, 101)
  assert.equal(page.items[0].unlimited, true)
  assert.equal(page.items[0].remaining_credits, null)
  assert.equal(page.items[0].consumed_credits, '18446744073709551614')
  assert.equal(budgetProgress(page.items[0]), 0)
  assert.equal(
    budgetSchema.safeParse({ ...item, remaining_credits: '0' }).success,
    false
  )
  assert.equal(
    budgetSchema.safeParse({ ...budgetFixture, remaining_credits: null })
      .success,
    false
  )
  const { unlimited: _unlimited, ...incomplete } = budgetFixture
  assert.equal(budgetSchema.safeParse(incomplete).success, false)
})

test('budget saves reject an unlimited or stale response after writing a finite limit', async () => {
  const { saveBudget } = await import('./budget-api')
  login()
  let calls = 0
  const draft = {
    scope: 'account' as const,
    period: 'month' as const,
    limit_credits: budgetFixture.limit_credits,
    expected_revision: 1,
  }
  for (const data of [
    { ...budgetFixture, unlimited: true, remaining_credits: null },
    { ...budgetFixture, revision: 1 },
  ]) {
    api.defaults.adapter = async (config) => {
      calls++
      return { config, data, headers: {}, status: 200, statusText: 'OK' }
    }
    await assert.rejects(saveBudget(scope, draft, 101), /unknown/)
  }
  assert.equal(calls, 2)
})

test('creation availability is private, strict, and distinguishable from an ordinary conflict', async () => {
  const { teamCreationStatus } = await import('./api')
  login()
  let calls = 0
  let result: unknown = { can_create: false }
  api.defaults.adapter = async (config) => {
    calls++
    assert.deepEqual(config.authScope, scope)
    assert.equal(config.url, '/core/v1/teams/creation-status')
    return { config, data: result, headers: {}, status: 200, statusText: 'OK' }
  }
  assert.deepEqual(await teamCreationStatus(scope), { can_create: false })
  result = { can_create: 'false' }
  await assert.rejects(teamCreationStatus(scope), /unavailable/)
  assert.equal(calls, 2)
  let code = 'identity_conflict'
  api.defaults.adapter = async (config) => {
    calls++
    throw Object.assign(new Error('Conflict'), {
      response: { status: 409, data: { error: { code } } },
    })
  }
  await assert.rejects(createTeam(scope, 'Synthetic'), /conflict/)
  code = 'team_creation_limit_reached'
  await assert.rejects(createTeam(scope, 'Synthetic'), /creation_limit/)
  await assert.rejects(
    updateMember(
      scope,
      101,
      { user_id: 502, role: 'member', can_spend: false, membership_version: 1 },
      'admin',
      true
    ),
    /conflict/
  )
  assert.equal(calls, 5)
})

test('role, invitation and credential lifecycle clients target their selected team and exact generation', async () => {
  const {
    listMembers,
    listInvitations,
    listKeys,
    renameTeam,
    inviteMember,
    transferTeam,
    closeTeam,
    revokeTeamKey,
  } = await import('./api')
  login()
  const team = {
    id: 101,
    account_id: 201,
    created_by_user_id: 501,
    version: 7,
    name: 'Synthetic team',
    role: 'owner' as const,
    membership_version: 0,
    can_spend: true,
  }
  const invitation: Invitation = {
    id: 41,
    team_id: 101,
    recipient_user_id: 502,
    role: 'member',
    can_spend: false,
    status: 'pending',
    expires_at: 2000000000,
  }
  type Expected = [string, string, unknown, number, unknown]
  const expected: Expected[] = [
    ['get', '/core/v1/teams/101/members?after=4', undefined, 200, []],
    ['get', '/core/v1/teams/101/invites?after=4', undefined, 200, []],
    ['get', '/core/v1/invites?after=3', undefined, 200, []],
    ['get', '/core/v1/teams/101/keys?after=1', undefined, 200, []],
    [
      'patch',
      '/core/v1/teams/101',
      { name: 'Renamed', expected_version: 7 },
      204,
      '',
    ],
    [
      'post',
      '/core/v1/teams/101/invites',
      {
        recipient_user_id: 502,
        role: 'member',
        can_spend: false,
        ttl_seconds: 86400,
      },
      201,
      { id: 41, secret: 'test-only' },
    ],
    ['post', '/core/v1/invites/41/accept', undefined, 200, { team_id: 101 }],
    ['post', '/core/v1/invites/41/reject', undefined, 204, ''],
    ['delete', '/core/v1/invites/41', undefined, 204, ''],
    [
      'post',
      '/core/v1/teams/101/owner',
      { new_owner_user_id: 502, expected_version: 7 },
      204,
      '',
    ],
    ['delete', '/core/v1/credentials/37', undefined, 204, ''],
    ['delete', '/core/v1/teams/101?version=7', undefined, 204, ''],
  ]
  api.defaults.adapter = async (config) => {
    const frame = expected.shift()
    assert.ok(frame, 'unexpected extra request')
    const [method, url, body, status, data] = frame
    assert.equal(config.method, method)
    assert.equal(config.url, url)
    assert.deepEqual(config.authScope, scope)
    assert.deepEqual(
      config.data == null ? undefined : JSON.parse(String(config.data)),
      body
    )
    return { config, status, data, headers: {}, statusText: 'Synthetic' }
  }
  await listMembers(scope, 101, 4)
  await listInvitations(scope, 101, 4)
  await listInvitations(scope, undefined, 3)
  await listKeys(scope, 101, 1)
  await renameTeam(scope, team, 'Renamed')
  await inviteMember(scope, 101, 502, 'member', false)
  await respondToInvite(scope, invitation, 'accept')
  await respondToInvite(scope, invitation, 'reject')
  await respondToInvite(scope, invitation, 'withdraw')
  await transferTeam(scope, team, 502)
  await revokeTeamKey(scope, 37)
  await closeTeam(scope, team)
  assert.deepEqual(expected, [])
})
