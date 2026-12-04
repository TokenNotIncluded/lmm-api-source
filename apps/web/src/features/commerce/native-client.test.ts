/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { afterEach, test } from 'node:test'

import {
  claimCampaign,
  type NativeCampaign,
} from '@/features/promotions/native-api'
import { api } from '@/lib/api'
import { useAuthStore } from '@/stores/auth-store'

import { commerceScope } from './native-client'

const original = useAuthStore.getState().auth
const adapter = api.defaults.adapter
function login(sid = 'synthetic-commerce-session') {
  useAuthStore.getState().auth.setBundle({
    user: { id: 51, role: 100, username: 'synthetic-commerce' },
    access_token: 'synthetic-commerce-token',
    token_type: 'Bearer',
    access_expires_at: 9999999999,
    session: {
      sid,
      current: true,
      login_method: 'password',
      ip: '127.0.0.1',
      user_agent: 'test',
      created_at: 1,
      last_active_at: 1,
      expires_at: 9999999999,
    },
  })
  const scope = commerceScope()
  assert.ok(scope)
  return scope
}
afterEach(() => {
  api.defaults.adapter = adapter
  useAuthStore.setState({ auth: original })
})
const campaign: NativeCampaign = {
  id: 'b'.repeat(64),
  revision: 1,
  spec: {
    kind: 'checkin',
    title: 'Synthetic',
    award_units: '100',
    budget_units: '300',
    max_claims: 3,
    max_claims_per_user: 1,
    starts_at: 1,
    ends_at: 9999999999,
    enabled: true,
  },
  spent_units: '0',
  reserved_units: '0',
  claims: 0,
  reserved_claims: 0,
}

test('check-in requests carry only the campaign and stable key, and validate returned entitlement', async () => {
  const scope = login()
  const operation_key = 'synthetic-reward-operation-0001'
  const result = {
    id: 'd'.repeat(64),
    campaign_id: campaign.id,
    amount_units: '100',
    journal_id: 13,
    claimed_at: 1700000000,
  }
  api.defaults.adapter = async (config) => {
    assert.deepEqual(JSON.parse(String(config.data)), { operation_key })
    assert.equal(
      config.url,
      `/core/v1/promotions/campaigns/${campaign.id}/checkin`
    )
    return { config, data: result, headers: {}, status: 200, statusText: 'OK' }
  }
  assert.deepEqual(await claimCampaign(scope, campaign, operation_key), result)
  api.defaults.adapter = async (config) => ({
    config,
    data: { ...result, amount_units: '200' },
    headers: {},
    status: 200,
    statusText: 'OK',
  })
  await assert.rejects(
    claimCampaign(scope, campaign, operation_key),
    /INVALID_RESPONSE/
  )
  await assert.rejects(
    claimCampaign(
      scope,
      { ...campaign, spec: { ...campaign.spec, kind: 'envelope' } },
      operation_key
    ),
    /PROMOTION_INVALID/
  )
})
