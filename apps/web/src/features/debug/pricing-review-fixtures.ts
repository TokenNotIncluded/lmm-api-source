/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import type { InternalAxiosRequestConfig } from 'axios'

import type { NativePricingDocument } from '@/features/pricing/catalog-contract'
import { useAuthStore } from '@/stores/auth-store'

const observedAt = 1790035200
const modelNames = [
  'gpt-5-mini',
  'claude-haiku-4-5-20251001',
  'google/gemma-4-31b-it:free',
]
const catalog = {
  schema_version: 1,
  visibility: 'session',
  observed_at: observedAt,
  credits_per_usd: 500_000,
  rate_basis: 'effective_group_rate',
  invocation_authorized: false,
  routing_version: 1,
  pricing_version: 1,
  image_pricing_version: null,
  groups: ['standard'],
  models: modelNames.map(
    (model, index): NativePricingDocument['models'][number] => ({
      id: `review:standard:${model}`,
      model,
      group: 'standard',
      apis: [
        ['openai-completions', 'anthropic-messages', 'google-generative-ai'][
          index
        ]!,
      ],
      billing_status: 'configured',
      token_price: {
        currency: 'USD',
        unit: 'million_tokens',
        rate_basis: 'effective_group_rate',
        group_multiplier: 1,
        input: 2,
        output: 6,
        cache_read: 0,
        cache_write: null,
        request: null,
        final_cost_depends_on_usage: true,
      },
      image_variants: [],
    })
  ),
} satisfies NativePricingDocument

// Synthetic prices for an explicitly selected local screenshot scenario.
export function createPricingReviewFixture() {
  const location = new URL(window.location.href)
  const enabled =
    ['127.0.0.1', 'localhost', '[::1]'].includes(location.hostname) &&
    ['/pricing', '/pricing/'].includes(location.pathname) &&
    location.searchParams.get('console_review') === '1' &&
    location.searchParams.get('pricing_review') === 'populated'

  return (config: InternalAxiosRequestConfig) => {
    if (
      !enabled ||
      !['/pricing', '/pricing/'].includes(window.location.pathname)
    ) {
      return undefined
    }
    const url = new URL(config.url ?? '', window.location.origin)
    const { user, session } = useAuthStore.getState().auth
    if (
      url.origin !== window.location.origin ||
      url.username ||
      url.password ||
      config.authMode !== 'session' ||
      !user ||
      !session
    ) {
      return undefined
    }

    const method = (config.method ?? 'get').toUpperCase()
    let data: unknown
    if (method === 'GET' && url.pathname === '/core/v1/pricing/session') {
      data = structuredClone(catalog)
    } else if (
      method === 'POST' &&
      url.pathname === '/core/v1/pricing/runtime'
    ) {
      let body: unknown
      try {
        body =
          typeof config.data === 'string'
            ? JSON.parse(config.data)
            : config.data
      } catch {
        return undefined
      }
      if (
        !body ||
        typeof body !== 'object' ||
        Object.keys(body).length !== 1 ||
        !('models' in body) ||
        !Array.isArray(body.models) ||
        body.models.length === 0 ||
        body.models.length > 200 ||
        !body.models.every(
          (model: unknown) =>
            typeof model === 'string' && modelNames.includes(model)
        )
      ) {
        return undefined
      }
      data = {
        schema_version: 1,
        visibility: 'session',
        observed_at: observedAt,
        data: Object.fromEntries(
          body.models.map((model: string) => [
            model,
            {
              status: 'unknown',
              source: 'routing_configuration',
              observed_at: observedAt,
            },
          ])
        ),
      }
    } else {
      return undefined
    }
    return {
      data,
      status: 200,
      statusText: 'Local fixture',
      headers: {},
      config,
    }
  }
}
