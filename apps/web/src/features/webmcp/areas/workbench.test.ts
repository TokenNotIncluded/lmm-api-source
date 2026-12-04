/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.
*/
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { api } from '@/lib/api'
import { ROLE } from '@/lib/roles'
import { useAuthStore } from '@/stores/auth-store'

import type { ModelContextTool, WebMcpRouter } from '../tool-kit'
import { workbenchTools } from './workbench'

function makeRouter() {
  const calls: Array<{ to: string; search?: Record<string, unknown> }> = []
  const router: WebMcpRouter = {
    navigate: async (options) => {
      calls.push(options)
      return undefined
    },
    subscribe: () => () => undefined,
  }
  return { router, calls }
}

function buildTools() {
  const { router, calls } = makeRouter()
  return { tools: workbenchTools({ router }), calls }
}

function byName(tools: readonly ModelContextTool[], name: string) {
  const tool = tools.find((entry) => entry.name === name)
  assert.ok(tool, `${name} is registered`)
  return tool
}

function signIn(role: number = ROLE.USER) {
  useAuthStore.setState({
    auth: {
      ...useAuthStore.getState().auth,
      user: { id: 1, role },
    } as never,
  })
}

function signOut() {
  useAuthStore.setState({
    auth: { ...useAuthStore.getState().auth, user: null } as never,
  })
}

const signal = () => new AbortController().signal

test('every workbench tool is uniquely named under the lmm_workbench area', () => {
  const { tools } = buildTools()
  assert.ok(tools.length > 0)
  const names = tools.map((tool) => tool.name)
  assert.equal(new Set(names).size, names.length)
  for (const name of names) {
    assert.match(
      name,
      /^lmm_workbench_[a-z0-9_]+$/,
      `${name} follows the area convention`
    )
  }
  for (const tool of tools) {
    assert.equal(typeof tool.title, 'string')
    assert.ok(
      (tool.title ?? '').length > 0,
      `${tool.name} has a translatable title`
    )
    assert.ok(tool.description.length > 0)
    assert.equal(typeof tool.execute, 'function')
  }
})

test('every navigation tool starts with lmm_workbench_open_', () => {
  const { tools } = buildTools()
  const opening = tools.filter((tool) => tool.name.includes('_open_'))
  assert.deepEqual(opening.map((tool) => tool.name).sort(), [
    'lmm_workbench_open_models_section',
    'lmm_workbench_open_ssmcp',
    'lmm_workbench_open_support_tickets',
  ])
})

test('read tools declare readOnlyHint and never consequentialHint', () => {
  const { tools } = buildTools()
  const reads = tools.filter((tool) =>
    ['lmm_workbench_list_api_keys', 'lmm_workbench_list_models'].includes(
      tool.name
    )
  )
  assert.equal(reads.length, 2)
  for (const tool of reads) {
    assert.equal(tool.annotations?.readOnlyHint, true, tool.name)
    assert.equal(tool.annotations?.consequentialHint, undefined, tool.name)
  }
})

test('signed-out accounts cannot run any workbench tool', async () => {
  signOut()
  const { tools } = buildTools()
  for (const tool of tools) {
    await assert.rejects(
      tool.execute({}, { signal: signal() }),
      /Sign in first/,
      `${tool.name} requires a signed-in account`
    )
  }
})

test('models section navigation only accepts known sections', async () => {
  signIn(ROLE.ADMIN)
  const { tools, calls } = buildTools()
  const tool = byName(tools, 'lmm_workbench_open_models_section')
  await assert.rejects(
    tool.execute({ section: 'secrets' }, { signal: signal() }),
    /section must be one of/
  )
  assert.equal(calls.length, 0)
  assert.deepEqual(
    await tool.execute({ section: 'metadata' }, { signal: signal() }),
    { section: 'metadata', note: 'Administrator accounts only.' }
  )
  assert.deepEqual(calls.at(-1), { to: '/models/metadata' })
})

test('admin-only workbench tools refuse a signed-in ordinary account', async () => {
  signIn(ROLE.USER)
  const { tools, calls } = buildTools()
  const adminOnly = [
    'lmm_workbench_list_models',

    'lmm_workbench_open_models_section',
  ]
  for (const name of adminOnly) {
    await assert.rejects(
      byName(tools, name).execute(
        { section: 'metadata' },
        { signal: signal() }
      ),
      /administrator account/,
      `${name} is admin-gated`
    )
  }
  assert.equal(calls.length, 0)
})

test('the key list never echoes a full key, only a mask', async () => {
  signIn()
  const { tools } = buildTools()
  const fullKey = 'abcdefghijklmnopqrstuvwxyz0123456789'
  const original = api.get
  api.get = (async () => ({
    data: {
      success: true,
      data: {
        items: [
          {
            id: 9,
            name: 'prod',
            key: fullKey,
            status: 1,
            remain_quota: 100,
            used_quota: 5,
            unlimited_quota: false,
            expired_time: -1,
            group: 'default',
          },
        ],
        total: 1,
      },
    },
  })) as typeof api.get
  try {
    const result = (await byName(tools, 'lmm_workbench_list_api_keys').execute(
      {},
      { signal: signal() }
    )) as { keys: Array<Record<string, unknown>> }
    const serialized = JSON.stringify(result)
    assert.ok(!serialized.includes(fullKey), 'the raw key never appears')
    assert.match(String(result.keys[0]?.masked_key), /•/)
    assert.equal(result.keys[0]?.never_expires, true)
  } finally {
    api.get = original
  }
})

test('retired bounties, channel sharing and deployments are absent from workbench discovery', () => {
  const { tools } = buildTools()
  assert.ok(
    !tools.some((tool) =>
      /bount|open_workspace|public_relay|todo|drawing|image_prompt|playground/.test(
        tool.name
      )
    )
  )
  assert.ok(
    !tools.some((tool) => tool.name === 'lmm_workbench_list_deployments')
  )
})

test('support navigation only forwards a known category and a reference id', async () => {
  signIn()
  const { tools, calls } = buildTools()
  const tool = byName(tools, 'lmm_workbench_open_support_tickets')
  await assert.rejects(
    tool.execute({ category: 'unknown' }, { signal: signal() }),
    /category must be one of/
  )
  assert.equal(calls.length, 0)
  await tool.execute(
    { category: 'technical', reference_id: 'CH-9' },
    { signal: signal() }
  )
  assert.deepEqual(calls.at(-1)?.search, {
    category: 'technical',
    referenceId: 'CH-9',
  })
})

test('aborted signals stop a tool before it navigates', async () => {
  signIn()
  const { tools, calls } = buildTools()
  const controller = new AbortController()
  controller.abort()
  await assert.rejects(
    byName(tools, 'lmm_workbench_open_support_tickets').execute(
      {},
      { signal: controller.signal }
    )
  )
  assert.equal(calls.length, 0)
})
