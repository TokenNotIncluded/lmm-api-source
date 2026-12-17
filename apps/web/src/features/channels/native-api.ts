/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import {
  isSafeNumber,
  LosslessNumber,
  parse as parseLosslessJson,
  stringify as stringifyLosslessJson,
} from 'lossless-json'
import { z } from 'zod'

import type { OfficialCatalog } from '@/features/system-settings/billing/official-price-toml'
import { api } from '@/lib/api'
import { ROLE } from '@/lib/roles'
import { useAuthStore } from '@/stores/auth-store'

import { balanceObservationSchema } from './types'

export type NativeVersion = { routing: number; pricing: number }
export type NativeCredentialRef = { id: number; revision: number }
export type NativeContext = {
  upstream_id: number
  upstream_model: string
  protocol: string
  endpoint: string
  max_input_tokens: number
  max_output_tokens: number
  enforces_output_token_limit?: boolean
  contract_revision: string
  [key: string]: unknown
}
export type NativeTarget = {
  id: number
  upstream_id: number
  upstream_model: string
  enabled: boolean
  priority: number
  weight: number
  speeds: string[]
  client_protocols?: string[] | null
  payload: string | Record<string, unknown>
  timeout_ms: number
}
export type NativeModelRoute = {
  id: number
  model: string
  group: string
  enabled: boolean
  speeds: string[]
  targets: NativeTarget[]
  failover: {
    max_attempts: number
    retry_on: string[]
    allow_replay_after_send: boolean
  }
}
export type NativeUpstream = {
  id: number
  endpoint: string
  protocol: string
  credential: NativeCredentialRef
  enabled: boolean
}
export type NativeVendor = { id: number; name: string; description: string }
export type NativeModelMetadata = {
  display_name: string
  description: string
  vendor_id: number | null
  tags?: string[]
}
export type NativePrices = {
  version: number
  rules: Array<Record<string, unknown>>
}
const providerPresetSchema = z.object({
  id: z.string(),
  protocol_endpoints: z
    .array(z.object({ protocol: z.string(), endpoint: z.string() }))
    .optional(),
  label: z.string(),
  icon: z.string(),
  protocol: z.string(),
  endpoint: z.string(),
})

export type NativeProviderPreset = z.infer<typeof providerPresetSchema>

const generationOperationSchema = z.object({
  segments: z.array(z.string()),
  model_action: z.string().nullable(),
  query: z.string().nullable(),
  stream: z.boolean(),
})
const generationProtocolSchema = z.object({
  protocol: z.string(),
  operations: z.array(generationOperationSchema),
})
export type NativeGenerationOperation = z.infer<
  typeof generationOperationSchema
>

export type NativeConfiguration = {
  provider_presets?: NativeProviderPreset[]
  generation_protocols?: z.infer<typeof generationProtocolSchema>[]
  catalog_preview?: boolean
  catalog_auto_sync_supported?: boolean
  version: NativeVersion
  channel_id_high_water?: number
  policy_sections?: string[]
  model_limits?: {
    total_timeout_ms: number
    default_target_timeout_ms?: number
  } | null
  routing: {
    version: number
    upstreams: NativeUpstream[]
    routes: NativeModelRoute[]
    groups: Array<{ name: string; enabled: boolean }>
    aliases: unknown[]
  }
  prices: NativePrices
  bindings: {
    official_prices?: OfficialCatalog
    balance_probes?: Record<string, NativeBalanceProbe>
    legacy_balance?: Record<string, NativeLegacyBalance>
    key_pools?: Record<
      string,
      { polling: boolean; disabled: NativeCredentialRef[] }
    >
    names: Record<string, string>
    tags?: Record<string, string>
    channel_groups?: Record<string, string[]>
    group_labels?: Record<string, string>
    channel_target_defaults?: Record<
      string,
      { priority?: number; weight?: number }
    >
    catalog_auto_sync?: Record<string, number>
    channel_providers?: Record<string, string>
    channel_notes?: Record<string, string>
    contexts: NativeContext[]
    vendors: Record<string, NativeVendor>
    models: Record<string, NativeModelMetadata>
    discoveries: Record<
      string,
      { models: string[]; observed_at: number; pending_models?: string[] }
    >
    price_drafts: Record<string, NativePriceDraft>
  }
  secret_storage_enabled: boolean
}
export type NativePriceDraft = {
  id: number
  name: string
  base_pricing_version: number
  prices: NativePrices
  updated_by: number
  updated_at: number
}
export type NativeKeyList = {
  version: NativeVersion
  active_reference: NativeCredentialRef
  active_key_preview?: string | null
  polling: boolean
  keys: Array<{
    reference: NativeCredentialRef
    label: string
    created_at: string
    enabled: boolean
    key_preview?: string | null
  }>
  plaintext_available: false
}
export type NativeKeyOperation =
  | { operation: 'add'; label: string; secret: string; activate: boolean }
  | {
      operation: 'add_many'
      keys: Array<{ label: string; secret: string }>
      polling: boolean
    }
  | { operation: 'activate'; reference: NativeCredentialRef }
  | { operation: 'set_polling'; enabled: boolean }
  | {
      operation: 'set_enabled'
      reference: NativeCredentialRef
      enabled: boolean
    }
  | { operation: 'remove'; reference: NativeCredentialRef }

export type NativeChannelBatchPatch = {
  enabled?: boolean
  tag?: string
  groups?: string[]
  priority?: number
  weight?: number
  timeout_ms?: number
}

const nativeIntegerError =
  'This configuration contains a number that cannot be edited safely in this browser.'
const maximumNativeInteger = 18_446_744_073_709_551_615n
const tariffRateFields = new Set([
  'input',
  'output',
  'cache_read',
  'cache_write',
  'cache_write_1h',
  'cache_write_12h',
])

function isTariffInteger(path: string[]): boolean {
  return (
    path.includes('tiered') &&
    path.at(-3) === 'rates' &&
    tariffRateFields.has(path.at(-2) ?? '') &&
    (path.at(-1) === 'numerator' || path.at(-1) === 'denominator')
  )
}

/** Keep IDs safe; only exact tariff fractions may use the native u64 range. */
export function assertNativeIntegers(
  value: unknown,
  path: string[] = []
): void {
  // Model parameters allow bounded decimals. Keep the original token through preview and publish.
  if (
    path.at(-4) === 'channel_overrides' &&
    /^[1-9]\d*$/.test(path.at(-3) ?? '') &&
    path.at(-2) === 'parameters'
  ) {
    const field = path.at(-1)
    const number = value instanceof LosslessNumber ? Number(value.value) : value
    if (
      typeof number === 'number' &&
      Number.isFinite(number) &&
      ((field === 'temperature' && number >= 0 && number <= 2) ||
        (field === 'top_p' && number > 0 && number <= 1))
    ) {
      return
    }
  }
  const tariffInteger = isTariffInteger(path)
  if (value instanceof LosslessNumber) {
    if (
      !tariffInteger ||
      !/^(0|[1-9]\d*)$/.test(value.value) ||
      BigInt(value.value) > maximumNativeInteger
    ) {
      throw new Error(nativeIntegerError)
    }
    return
  }
  if (
    (typeof value === 'number' && !Number.isSafeInteger(value)) ||
    typeof value === 'bigint' ||
    (tariffInteger && (typeof value !== 'number' || value < 0))
  ) {
    throw new Error(nativeIntegerError)
  }
  if (Array.isArray(value)) {
    value.forEach((item, index) =>
      assertNativeIntegers(item, [...path, String(index)])
    )
  } else if (value !== null && typeof value === 'object') {
    Object.entries(value).forEach(([key, item]) =>
      assertNativeIntegers(item, [...path, key])
    )
  }
}

function parseNativeJson(text: string): unknown {
  return parseLosslessJson(text, undefined, {
    parseNumber: (literal) =>
      isSafeNumber(literal) && Number.isSafeInteger(Number(literal))
        ? Number(literal)
        : new LosslessNumber(literal),
  })
}

/** Use the same exact codec for transport, the JSON editor and visual edits. */
export function stringifyNativeDocument(
  value: unknown,
  space?: number,
  path: string[] = []
): string {
  assertNativeIntegers(value, path)
  const document = stringifyLosslessJson(value, undefined, space)
  if (document === undefined) {
    throw new Error('Configuration must be a JSON object.')
  }
  return document
}

export function parseNativeDocument(
  text: string,
  path: string[] = []
): Record<string, unknown> {
  const value = parseNativeJson(text)
  if (!value || Array.isArray(value) || typeof value !== 'object') {
    throw new Error('Configuration must be a JSON object.')
  }
  assertNativeIntegers(value, path)
  return value as Record<string, unknown>
}
export type NativeRoutingScope = {
  userId: number
  sessionId: string
  role: number
}
export function readNativeRoutingScope(
  auth = useAuthStore.getState().auth
): NativeRoutingScope | undefined {
  const user = auth.user
  const session = auth.session
  if (
    !user ||
    !Number.isSafeInteger(user.id) ||
    user.id <= 0 ||
    !session?.sid ||
    (user.role !== ROLE.ADMIN && user.role !== ROLE.SUPER_ADMIN)
  ) {
    return undefined
  }
  return { userId: user.id, sessionId: session.sid, role: user.role }
}
function currentScope(scope: NativeRoutingScope): void {
  const current = readNativeRoutingScope()
  if (
    !current ||
    current.userId !== scope.userId ||
    current.sessionId !== scope.sessionId ||
    current.role !== scope.role
  ) {
    throw new Error(
      'The administrative session changed. Reload before continuing.'
    )
  }
}
const versionSchema = z.object({
  routing: z.number().int().positive().max(Number.MAX_SAFE_INTEGER),
  pricing: z.number().int().positive().max(Number.MAX_SAFE_INTEGER),
})
export async function nativeRequest<T>(
  scope: NativeRoutingScope,
  method: 'GET' | 'POST' | 'PUT' | 'DELETE',
  path: string,
  data?: unknown,
  options?: { signal?: AbortSignal }
): Promise<T> {
  currentScope(scope)
  if (data !== undefined) assertNativeIntegers(data)
  const response = await api.request<{
    success: boolean
    message?: string
    data: T
  }>({
    method,
    url: path,
    data,
    transformRequest: [
      (body, headers) => {
        if (body === undefined) return undefined
        headers.setContentType('application/json')
        return stringifyNativeDocument(body)
      },
    ],
    transformResponse: [
      (body) => (typeof body === 'string' ? parseNativeJson(body) : body),
    ],
    authScope: { userId: scope.userId, sessionId: scope.sessionId },
    // Read-only projections can recover within the initiating session.
    // Publications and previews still require one explicit submission.
    skipAuthRefresh: method !== 'GET',
    skipBusinessError: true,
    skipErrorHandler: true,
    disableDuplicate: true,
    timeout: 15_000,
    signal: options?.signal,
  })
  currentScope(scope)
  if (
    response.data?.success !== true ||
    !Object.hasOwn(response.data, 'data')
  ) {
    throw new Error(
      response.data?.message || 'The operation did not return a valid result.'
    )
  }
  assertNativeIntegers(response.data.data)
  if (method !== 'GET' && !path.endsWith('/preview')) {
    const input = data as { expected_version?: unknown }
    const result = response.data.data as { version?: unknown }
    const expected = versionSchema.parse(input?.expected_version)
    const version = versionSchema.safeParse(result?.version)
    if (
      !version.success ||
      version.data.routing !== expected.routing + 1 ||
      version.data.pricing < expected.pricing
    ) {
      throw new Error('The save result is unknown. Reload before continuing.')
    }
  }
  return response.data.data
}
export const NATIVE_ROOT = '/core/v1/admin/routing'

export async function updateNativeChannels(
  scope: NativeRoutingScope,
  expectedVersion: NativeVersion,
  ids: number[],
  patch: NativeChannelBatchPatch
) {
  const selected = z
    .array(z.number().int().positive().safe())
    .min(1)
    .max(1000)
    .parse(ids)
  if (new Set(selected).size !== selected.length) {
    throw new Error('Duplicate channel selection')
  }
  const changes = z
    .object({
      enabled: z.boolean().optional(),
      tag: z.string().max(128).optional(),
      groups: z.array(z.string().min(1)).min(1).optional(),
      priority: z.number().int().min(0).max(65_535).optional(),
      weight: z.number().int().min(0).max(4_294_967_295).optional(),
      timeout_ms: z.number().int().min(1).max(3_600_000).optional(),
    })
    .strict()
    .refine((value) => Object.keys(value).length > 0)
    .parse(patch)
  const receipt = z
    .object({
      version: versionSchema,
      updated: z.number().int().positive().safe(),
      target_count: z.number().int().nonnegative().safe(),
    })
    .parse(
      await nativeRequest<unknown>(
        scope,
        'PUT',
        `${NATIVE_ROOT}/channels/batch/configuration`,
        {
          expected_version: expectedVersion,
          ids: selected,
          patch: changes,
        }
      )
    )
  if (receipt.updated !== selected.length) {
    throw new Error('The save result is unknown. Reload before continuing.')
  }
  return receipt
}
export const nativeBalanceProbeSchema = z
  .object({
    path: z
      .string()
      .refine(
        (path) =>
          path.startsWith('/') &&
          !path.startsWith('//') &&
          !/[?#\\\s]/.test(path) &&
          !/\p{Cc}/u.test(path)
      ),
    json_pointer: z
      .string()
      .refine(
        (pointer) => pointer.startsWith('/') && !/~(?:[^01]|$)/.test(pointer)
      ),
    unit_label: z
      .string()
      .refine((label) => [...label].length <= 32 && !/\p{Cc}/u.test(label))
      .nullable(),
  })
  .passthrough()
export type NativeBalanceProbe = z.infer<typeof nativeBalanceProbeSchema>

export const nativeLegacyBalanceSchema = z
  .object({
    channel_type: z.number().int().min(0).max(4_294_967_295),
    cny_per_usd: z
      .string()
      .max(32)
      .refine(
        (rate) =>
          /^\+?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(rate) &&
          Number.isFinite(Number(rate)) &&
          Number(rate) > 0
      )
      .optional(),
  })
  .strict()
  .refine(
    (legacy) =>
      legacy.cny_per_usd === undefined || [25, 43].includes(legacy.channel_type)
  )
export type NativeLegacyBalance = z.infer<typeof nativeLegacyBalanceSchema>
export type NativeBalanceConfiguration = {
  version: NativeVersion
  probe: NativeBalanceProbe | null
  legacy: NativeLegacyBalance | null
}

export async function getNativeBalanceConfiguration(
  scope: NativeRoutingScope,
  id: number
): Promise<NativeBalanceConfiguration> {
  z.number().int().positive().safe().parse(id)
  const config = await getNativeConfiguration(scope)
  if (!config.routing.upstreams.some((upstream) => upstream.id === id)) {
    throw new Error('Channel no longer exists')
  }
  return {
    version: config.version,
    probe: config.bindings.balance_probes?.[id] ?? null,
    legacy: config.bindings.legacy_balance?.[id] ?? null,
  }
}

export async function saveNativeLegacyBalance(
  scope: NativeRoutingScope,
  id: number,
  expectedVersion: NativeVersion,
  legacy: NativeLegacyBalance | null
): Promise<NativeBalanceConfiguration> {
  z.number().int().positive().safe().parse(id)
  const parsed =
    legacy === null ? null : nativeLegacyBalanceSchema.parse(legacy)
  const receipt = z
    .object({
      version: versionSchema,
      probe: z.null(),
      legacy: nativeLegacyBalanceSchema.nullable(),
    })
    .safeParse(
      await nativeRequest<unknown>(
        scope,
        'PUT',
        `${NATIVE_ROOT}/channels/${id}/balance-config`,
        {
          expected_version: expectedVersion,
          probe: null,
          legacy: parsed,
        }
      )
    )
  if (!receipt.success) {
    throw new Error('The save result is unknown. Reload before continuing.')
  }
  const saved = receipt.data
  if (
    saved.legacy?.channel_type !== parsed?.channel_type ||
    saved.legacy?.cny_per_usd !== parsed?.cny_per_usd
  ) {
    throw new Error('The save result is unknown. Reload before continuing.')
  }
  return saved
}

const configurationSchema = z.object({
  provider_presets: z.array(providerPresetSchema).optional(),
  generation_protocols: z.array(generationProtocolSchema).optional(),
  catalog_preview: z.boolean().optional(),
  catalog_auto_sync_supported: z.boolean().optional(),
  version: versionSchema,
  policy_sections: z.array(z.string()).optional(),
  channel_id_high_water: z.number().int().nonnegative().safe().optional(),
  model_limits: z
    .object({
      total_timeout_ms: z.number().int().positive().safe(),
      default_target_timeout_ms: z.number().int().positive().safe().optional(),
    })
    .nullish(),
  routing: z.object({
    version: z.number(),
    upstreams: z.array(
      z.object({
        id: z.number(),
        endpoint: z.string(),
        protocol: z.string(),
        credential: z.object({ id: z.number(), revision: z.number() }),
        enabled: z.boolean(),
      })
    ),
    routes: z.array(
      z.object({
        id: z.number(),
        model: z.string(),
        group: z.string(),
        enabled: z.boolean(),
        speeds: z.array(z.string()),
        targets: z.array(
          z.object({
            id: z.number(),
            upstream_id: z.number(),
            upstream_model: z.string(),
            enabled: z.boolean(),
            priority: z.number(),
            weight: z.number(),
            speeds: z.array(z.string()),
            client_protocols: z.array(z.string()).nullish(),
            payload: z.union([z.string(), z.record(z.string(), z.unknown())]),
            timeout_ms: z.number(),
          })
        ),
        failover: z.object({
          max_attempts: z.number(),
          retry_on: z.array(z.string()),
          allow_replay_after_send: z.boolean(),
        }),
      })
    ),
    groups: z.array(z.object({ name: z.string(), enabled: z.boolean() })),
    aliases: z.array(z.unknown()),
  }),
  prices: z.object({
    version: z.number(),
    rules: z.array(z.record(z.string(), z.unknown())),
  }),
  bindings: z.object({
    official_prices: z.record(z.string(), z.unknown()).optional(),
    balance_probes: z.record(z.string(), nativeBalanceProbeSchema).default({}),
    legacy_balance: z.record(z.string(), nativeLegacyBalanceSchema).default({}),
    key_pools: z
      .record(
        z.string(),
        z.object({
          polling: z.boolean(),
          disabled: z.array(
            z.object({
              id: z.number().int().positive(),
              revision: z.number().int().positive(),
            })
          ),
        })
      )
      .default({}),
    names: z.record(z.string(), z.string()),
    tags: z.record(z.string(), z.string()).optional(),
    channel_groups: z.record(z.string(), z.array(z.string()).min(1)).optional(),
    group_labels: z.record(z.string(), z.string()).optional(),
    channel_target_defaults: z
      .record(
        z.string(),
        z.object({
          priority: z.number().int().optional(),
          weight: z.number().int().optional(),
        })
      )
      .optional(),
    catalog_auto_sync: z
      .record(z.string(), z.number().int().positive())
      .optional(),
    channel_providers: z.record(z.string(), z.string()).optional(),
    channel_notes: z.record(z.string(), z.string()).optional(),
    contexts: z.array(
      z
        .object({
          upstream_id: z.number(),
          upstream_model: z.string(),
          protocol: z.string(),
          endpoint: z.string(),
          max_input_tokens: z.number(),
          max_output_tokens: z.number(),
          enforces_output_token_limit: z.boolean().optional(),
          contract_revision: z.string(),
        })
        .passthrough()
    ),
    vendors: z.record(
      z.string(),
      z.object({ id: z.number(), name: z.string(), description: z.string() })
    ),
    models: z.record(
      z.string(),
      z.object({
        display_name: z.string(),
        tags: z.array(z.string()).optional(),
        description: z.string(),
        vendor_id: z.number().nullable(),
      })
    ),
    discoveries: z.record(
      z.string(),
      z.object({
        models: z.array(z.string()),
        observed_at: z.number().int().min(1).max(253_402_300_799),
        pending_models: z.array(z.string()).optional(),
      })
    ),
    price_drafts: z.record(
      z.string(),
      z.object({
        id: z.number(),
        name: z.string(),
        base_pricing_version: z.number(),
        prices: z.object({
          version: z.number(),
          rules: z.array(z.record(z.string(), z.unknown())),
        }),
        updated_by: z.number(),
        updated_at: z.number().int().min(1).max(253_402_300_799),
      })
    ),
  }),
  secret_storage_enabled: z.boolean(),
})
export async function getNativeConfiguration(
  scope: NativeRoutingScope
): Promise<NativeConfiguration> {
  const data = await nativeRequest<unknown>(
    scope,
    'GET',
    `${NATIVE_ROOT}/configuration`
  )
  const parsed = configurationSchema.parse(data)
  if (
    parsed.version.routing !== parsed.routing.version ||
    parsed.version.pricing !== parsed.prices.version
  ) {
    throw new Error('The routing snapshot changed. Reload before continuing.')
  }
  return parsed as NativeConfiguration
}

const credentialRefSchema = z.object({
  id: z.number().int().positive(),
  revision: z.number().int().positive(),
})
const keyListSchema = z.object({
  version: versionSchema,
  active_reference: credentialRefSchema,
  active_key_preview: z.string().nullish(),
  polling: z.boolean(),
  keys: z.array(
    z.object({
      reference: credentialRefSchema,
      label: z.string(),
      created_at: z.string(),
      enabled: z.boolean(),
      key_preview: z.string().nullish(),
    })
  ),
  plaintext_available: z.literal(false),
})
export async function getNativeKeys(
  scope: NativeRoutingScope,
  id: number
): Promise<NativeKeyList> {
  assertNativeIntegers(id)
  if (id <= 0) throw new Error('Invalid channel ID')
  return keyListSchema.parse(
    await nativeRequest<unknown>(
      scope,
      'GET',
      `${NATIVE_ROOT}/channels/${id}/keys`
    )
  )
}
export async function changeNativeKey(
  scope: NativeRoutingScope,
  id: number,
  expectedVersion: NativeVersion,
  operation: NativeKeyOperation
) {
  z.number().int().positive().max(Number.MAX_SAFE_INTEGER).parse(id)
  versionSchema.parse(expectedVersion)
  if (operation.operation === 'add_many') {
    z.array(
      z.object({ label: z.string().min(1).max(128), secret: z.string().min(1) })
    )
      .min(1)
      .max(100)
      .parse(operation.keys)
    if (
      new Set(operation.keys.map((key) => key.secret)).size !==
      operation.keys.length
    ) {
      throw new Error('Enter 1 to 100 different keys, one per line.')
    }
  }
  const result = z
    .object({
      version: versionSchema,
      reference: credentialRefSchema,
      imported_count: z.number().int().positive().optional(),
    })
    .parse(
      await nativeRequest<unknown>(
        scope,
        'POST',
        `${NATIVE_ROOT}/channels/${id}/keys`,
        { expected_version: expectedVersion, ...operation }
      )
    )
  if (
    operation.operation === 'add_many' &&
    result.imported_count !== operation.keys.length
  ) {
    throw new Error('The save result is unknown. Reload before continuing.')
  }
  return result
}

const copyReceiptSchema = z.object({
  id: z.number().int().positive().max(Number.MAX_SAFE_INTEGER),
  version: versionSchema,
})

export async function copyNativeChannel(
  scope: NativeRoutingScope,
  id: number,
  expectedVersion: NativeVersion,
  suffix: string,
  resetBalance = true
) {
  z.number().int().positive().max(Number.MAX_SAFE_INTEGER).parse(id)
  versionSchema.parse(expectedVersion)
  const receipt = copyReceiptSchema.parse(
    await nativeRequest<unknown>(
      scope,
      'POST',
      `${NATIVE_ROOT}/channels/${id}/copy`,
      {
        expected_version: expectedVersion,
        suffix,
        ...(resetBalance ? {} : { reset_balance: false }),
      }
    )
  )
  if (
    receipt.id === id ||
    receipt.version.pricing !== expectedVersion.pricing
  ) {
    throw new Error('The save result is unknown. Reload before continuing.')
  }
  return receipt
}

const usageCounter = z.string().regex(/^(0|[1-9]\d{0,511})$/)
const nativeChannelUsageSchema = z
  .object({
    scope: z.literal('native_channel_window'),
    start_timestamp: z.number().int().safe().nonnegative(),
    end_timestamp: z.number().int().safe().nonnegative(),
    gross_settled_credits: usageCounter,
    refunded_credits: usageCounter,
    net_used_credits: z.string().regex(/^-?(0|[1-9]\d{0,511})$/),
    settled_requests: usageCounter,
    pending_potential_requests: usageCounter,
    unknown_provenance_requests: usageCounter,
    credits_per_usd: z.literal('500000'),
    historical_coverage: z.literal(false),
  })
  .refine(
    (usage) =>
      usage.end_timestamp > usage.start_timestamp &&
      usage.end_timestamp - usage.start_timestamp <= 31 * 86400
  )

export type NativeChannelUsage = z.infer<typeof nativeChannelUsageSchema>

/** Omitted timestamps ask the server for its current 31-day window. */
export async function getNativeChannelUsage(
  scope: NativeRoutingScope,
  id: number,
  signal?: AbortSignal
): Promise<NativeChannelUsage> {
  z.number().int().positive().max(Number.MAX_SAFE_INTEGER).parse(id)
  return nativeChannelUsageSchema.parse(
    await nativeRequest<unknown>(
      scope,
      'GET',
      `${NATIVE_ROOT}/channels/${id}/usage`,
      undefined,
      { signal }
    )
  )
}

export async function getNativeChannelBalance(
  scope: NativeRoutingScope,
  id: number,
  signal?: AbortSignal
) {
  z.number().int().positive().safe().parse(id)
  return balanceObservationSchema.parse(
    await nativeRequest<unknown>(
      scope,
      'GET',
      `${NATIVE_ROOT}/channels/${id}/balance`,
      undefined,
      { signal }
    )
  )
}

export async function saveNativeBalanceProbe(
  scope: NativeRoutingScope,
  id: number,
  expectedVersion: NativeVersion,
  probe: NativeBalanceProbe | null
) {
  z.number().int().positive().safe().parse(id)
  const parsed = probe === null ? null : nativeBalanceProbeSchema.parse(probe)
  return z
    .object({ version: versionSchema })
    .parse(
      await nativeRequest<unknown>(
        scope,
        'PUT',
        `${NATIVE_ROOT}/channels/${id}/balance-config`,
        { expected_version: expectedVersion, probe: parsed }
      )
    )
}

const channelAmountsSchema = z
  .object({
    gross_settled_credits: usageCounter,
    refunded_credits: usageCounter,
    net_used_credits: usageCounter,
  })
  .refine(
    (amounts) =>
      BigInt(amounts.gross_settled_credits) -
        BigInt(amounts.refunded_credits) ===
      BigInt(amounts.net_used_credits)
  )
const nativeChannelTotalsSchema = z
  .object({
    ...nativeChannelUsageSchema.shape,
    scope: z.literal('native_channel_totals'),
  })
  .refine((usage) => usage.end_timestamp >= usage.start_timestamp)
const signedInteger = z.string().regex(/^(0|-?[1-9]\d{0,127})$/)
const recordedUsd = z.string().regex(/^-?(0|[1-9]\d{0,63})(\.\d{1,18})?$/)
const legacyOpeningSchema = z.object({
  kind: z.enum(['imported', 'copied']),
  source_channel_id: usageCounter,
  raw_used_quota: signedInteger,
  credits_per_usd: z.string().regex(/^[1-9]\d{0,15}$/),
  recorded_usd: recordedUsd,
  observed_at: z.number().int().positive().safe().nullable(),
  archive_sha256: z.string().regex(/^[0-9a-f]{64}$/),
})
const channelLifetimeSchema = z
  .intersection(
    z.object({
      basis: z.enum(['native', 'legacy_recorded_plus_native']),
      legacy_opening: legacyOpeningSchema.nullable(),
    }),
    z.discriminatedUnion('complete', [
      z.object({
        complete: z.literal(true),
        total_usd: recordedUsd,
        exact_usd_numerator: signedInteger,
        exact_usd_denominator: z.string().regex(/^[1-9]\d{0,127}$/),
      }),
      z.object({
        complete: z.literal(false),
        total_usd: z.null(),
        exact_usd_numerator: z.null(),
        exact_usd_denominator: z.null(),
      }),
    ])
  )
  .refine(
    (lifetime) =>
      (lifetime.basis === 'native') === (lifetime.legacy_opening === null)
  )
const nativeChannelCountersSchema = z
  .object({
    lifetime: channelLifetimeSchema.optional(),
    balance: balanceObservationSchema,
    native: nativeChannelTotalsSchema,
    inherited: channelAmountsSchema.nullable(),
    combined: channelAmountsSchema,
    historical_coverage: z.boolean(),
    complete: z.boolean(),
    used_quota: usageCounter.nullable(),
    credits_per_usd: z.literal('500000'),
  })
  .refine((counters) => {
    const inherited = counters.inherited
    if (
      BigInt(counters.native.gross_settled_credits) -
        BigInt(counters.native.refunded_credits) !==
      BigInt(counters.native.net_used_credits)
    ) {
      return false
    }
    return (
      BigInt(counters.native.gross_settled_credits) +
        BigInt(inherited?.gross_settled_credits ?? '0') ===
        BigInt(counters.combined.gross_settled_credits) &&
      BigInt(counters.native.refunded_credits) +
        BigInt(inherited?.refunded_credits ?? '0') ===
        BigInt(counters.combined.refunded_credits) &&
      (!counters.lifetime?.complete ||
        counters.native.unknown_provenance_requests === '0') &&
      (counters.complete
        ? counters.historical_coverage &&
          counters.native.unknown_provenance_requests === '0' &&
          counters.used_quota === counters.combined.net_used_credits
        : counters.used_quota === null)
    )
  })
export type NativeChannelCounters = z.infer<typeof nativeChannelCountersSchema>

export async function getNativeChannelCounters(
  scope: NativeRoutingScope,
  id: number,
  signal?: AbortSignal
): Promise<NativeChannelCounters> {
  z.number().int().positive().safe().parse(id)
  return nativeChannelCountersSchema.parse(
    await nativeRequest<unknown>(
      scope,
      'GET',
      `${NATIVE_ROOT}/channels/${id}/counters`,
      undefined,
      { signal }
    )
  )
}
