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

import { publicToolsTools } from './public-tools'

const tools = publicToolsTools({
  router: { navigate: async () => undefined, subscribe: () => () => undefined },
})
const options = { signal: new AbortController().signal }

function tool(name: string) {
  const found = tools.find((entry) => entry.name === name)
  assert.ok(found)
  return found
}

test('security reads expose current moderation policy and statistics', async () => {
  const get = api.get
  const calls: string[] = []
  const moderation = {
    enabled: true,
    assistant_enabled: false,
    engine: 'openai_moderation',
    async: true,
    group_policies: {
      default: { mode: 'strict', category_fines_usd: { violence: 0.5 } },
    },
    supported_inputs: ['text'],
    notice_only: false,
  }
  const stats = {
    pending: 2,
    running: 1,
    completed: 7,
    failed: 0,
    cancelled: 0,
    flagged: 3,
    fined: 1,
    charged_quota: 250000,
  }
  api.get = (async (url: string) => {
    calls.push(url)
    const data =
      url === '/api/security/policy'
        ? {
            policy_version: 'current',
            reference_effective_date: '2026-10-07',
            reference_url: 'https://example.test/policy',
            alignment: 'current moderation',
            moderation,
          }
        : { moderation: stats }
    return { data: { success: true, data } }
  }) as typeof api.get
  try {
    assert.deepEqual(await tool('lmm_security_read').execute({}, options), {
      page: '/security',
      policy: {
        version: 'current',
        alignment: 'current moderation',
        reference_effective_date: '2026-10-07',
        reference_url: 'https://example.test/policy',
        moderation,
      },
      stats: { moderation: stats },
    })
    assert.deepEqual(calls.sort(), [
      '/api/security/policy',
      '/api/security/stats',
    ])
  } finally {
    api.get = get
  }
})
