/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.
*/
import { api } from '@/lib/api'

import {
  clip,
  EMPTY_INPUT_SCHEMA,
  ensureNotAborted,
  ensureObject,
  optionalEnum,
  optionalInteger,
  optionalString,
  requireAdmin,
  requireSignedIn,
  type WebMcpToolFactory,
} from '../tool-kit'

/**
 * Workbench area tools: the developer-facing console surfaces — API keys,
 * models, the tool market, support and public relays.
 *
 * Secrets rule: no tool here ever returns a complete API key. The key list
 * exposes a locally masked preview plus name, id, status, quota and expiry
 * only; the page itself is where a full key is copied.
 */

const EMPTY = EMPTY_INPUT_SCHEMA

/** Derive a display-only mask; never returns the key itself. */
function maskKey(value: unknown): string | null {
  if (typeof value !== 'string' || value.length === 0) return null
  if (value.length <= 12) return '••••'
  return `${value.slice(0, 5)}••••${value.slice(-4)}`
}

/** `expired_time` is -1 (or absent) for a key that never expires. */
function keyExpiry(value: unknown) {
  const seconds =
    typeof value === 'number' && Number.isFinite(value) ? value : null
  if (seconds === null || seconds === -1) {
    return { expired_at: null, never_expires: true, expired: false }
  }
  return {
    expired_at: new Date(seconds * 1000).toISOString(),
    never_expires: false,
    expired: seconds < Math.floor(Date.now() / 1000),
  }
}

type ApiEnvelope<T> = { success: boolean; message?: string; data?: T }

async function apiGet<T>(url: string, signal: AbortSignal): Promise<T> {
  ensureNotAborted(signal)
  const response = await api.get<ApiEnvelope<T>>(url, { signal })
  ensureNotAborted(signal)
  if (!response.data.success) {
    throw new Error(response.data.message || 'Request failed')
  }
  return response.data.data as T
}

export const workbenchTools: WebMcpToolFactory = ({ router }) => [
  {
    name: 'lmm_workbench_list_api_keys',
    title: 'List my API keys',
    description:
      'List the signed-in account’s API keys with name, id, status, quota, expiry and a locally masked preview. Never returns a complete key; the user copies a full key on the /keys page.',
    inputSchema: {
      type: 'object',
      properties: {
        keyword: { type: 'string', maxLength: 64 },
        status: { type: 'string', maxLength: 8 },
      },
      additionalProperties: false,
    },
    annotations: { readOnlyHint: true, untrustedContentHint: true },
    execute: async (rawInput, { signal }) => {
      requireSignedIn()
      const input = ensureObject(rawInput)
      const keyword = optionalString(input, 'keyword', 64)
      const status = optionalString(input, 'status', 8)
      const payload = keyword
        ? await apiGet<{
            items?: Array<Record<string, unknown>>
            total?: number
          }>(
            `/api/token/search?keyword=${encodeURIComponent(keyword)}&p=1&size=50`,
            signal
          )
        : await apiGet<{
            items?: Array<Record<string, unknown>>
            total?: number
          }>('/api/token/?p=1&size=50', signal)
      const items = Array.isArray(payload.items) ? payload.items : []
      const keys = items
        .filter((item) => !status || String(item.status) === status)
        .slice(0, 50)
        .map((item) => {
          const expiry = keyExpiry(item.expired_time)
          return {
            id: item.id ?? null,
            name: clip(item.name, 60),
            masked_key: maskKey(item.key),
            status: item.status ?? null,
            unlimited_quota: item.unlimited_quota === true,
            remain_quota: item.unlimited_quota
              ? null
              : (item.remain_quota ?? null),
            used_quota: item.used_quota ?? null,
            group: clip(item.group, 40),
            model_limits_enabled: item.model_limits_enabled === true,
            ...expiry,
          }
        })
      return {
        count: keys.length,
        total: typeof payload.total === 'number' ? payload.total : keys.length,
        note: 'Complete keys are shown only on the /keys page, once, at creation time.',
        keys,
      }
    },
  },
  {
    name: 'lmm_workbench_list_models',
    title: 'List model records',
    description:
      'List model records from the models console (admin-only page). Returns name, vendor, status and tags. Public pricing lives in lmm_model_prices.',
    inputSchema: {
      type: 'object',
      properties: {
        keyword: { type: 'string', maxLength: 64 },
        page_size: { type: 'integer', minimum: 1, maximum: 50 },
      },
      additionalProperties: false,
    },
    annotations: { readOnlyHint: true },
    execute: async (rawInput, { signal }) => {
      requireAdmin()
      const input = ensureObject(rawInput)
      const keyword = optionalString(input, 'keyword', 64)
      const pageSize = optionalInteger(input, 'page_size', 1, 50) ?? 30
      const payload = keyword
        ? await apiGet<{
            items?: Array<Record<string, unknown>>
            total?: number
          }>(
            `/api/models/search?keyword=${encodeURIComponent(keyword)}&p=1&page_size=${pageSize}`,
            signal
          )
        : await apiGet<{
            items?: Array<Record<string, unknown>>
            total?: number
          }>(`/api/models/?p=1&page_size=${pageSize}`, signal)
      const items = Array.isArray(payload.items) ? payload.items : []
      return {
        count: items.length,
        total: typeof payload.total === 'number' ? payload.total : items.length,
        models: items.slice(0, pageSize).map((item) => ({
          id: item.id ?? null,
          model_name: clip(item.model_name, 100),
          vendor_id: item.vendor_id ?? null,
          status: item.status ?? null,
          tags: clip(item.tags, 80),
          operational_status: clip(item.operational_status, 20),
          updated_time: item.updated_time ?? null,
        })),
      }
    },
  },
  {
    name: 'lmm_workbench_open_models_section',
    title: 'Open a models section',
    description:
      'Open the model records page. Requires an administrator account.',
    inputSchema: {
      type: 'object',
      properties: {
        section: { type: 'string', enum: ['metadata'] },
      },
      required: ['section'],
      additionalProperties: false,
    },
    execute: async (rawInput, { signal }) => {
      requireAdmin()
      const input = ensureObject(rawInput)
      const section =
        optionalEnum(input, 'section', ['metadata'] as const) ?? 'metadata'
      ensureNotAborted(signal)
      await router.navigate({ to: `/models/${section}` })
      return { section, note: 'Administrator accounts only.' }
    },
  },
  {
    name: 'lmm_workbench_open_ssmcp',
    title: 'Open ssmcpd',
    description: 'Open the ssmcpd MCP relay setup page.',
    inputSchema: EMPTY,
    execute: async (_rawInput, { signal }) => {
      requireSignedIn()
      ensureNotAborted(signal)
      await router.navigate({ to: '/ssmcp' })
      return { path: '/ssmcp' }
    },
  },
  {
    name: 'lmm_workbench_open_support_tickets',
    title: 'Open support tickets',
    description:
      'Open /support to read and write support tickets. Nothing is submitted by this tool; drafts stay in the page.',
    inputSchema: {
      type: 'object',
      properties: {
        category: {
          type: 'string',
          enum: [
            'bounty_dispute',
            'refund',
            'invoice',
            'technical',
            'billing',
            'account',
            'other',
          ],
        },
        reference_id: { type: 'string', maxLength: 64 },
      },
      additionalProperties: false,
    },
    execute: async (rawInput, { signal }) => {
      requireSignedIn()
      const input = ensureObject(rawInput)
      const category = optionalEnum(input, 'category', [
        'bounty_dispute',
        'refund',
        'invoice',
        'technical',
        'billing',
        'account',
        'other',
      ] as const)
      const referenceId = optionalString(input, 'reference_id', 64)
      const search: Record<string, string> = {}
      if (category) search.category = category
      if (referenceId) search.referenceId = referenceId
      ensureNotAborted(signal)
      await router.navigate({ to: '/support', search })
      return { path: '/support', search }
    },
  },
]
