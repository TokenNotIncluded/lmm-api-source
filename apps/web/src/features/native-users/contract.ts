/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { z } from 'zod'

import { NativeUsersFailure } from './access'

// Exact literal from the frozen Core CONTRACT-v2, never a client permission grant.
export const NATIVE_USERS_CAPABILITIES = {
  filters: ['keyword', 'group', 'role', 'status', 'team_id'],
  sorts: [
    'id',
    'username',
    'display_name',
    'core_created_at',
    'registered_at',
    'groups',
    'role',
    'status',
  ],
  implemented_write_actions: ['create'],
  unavailable_projections: [
    'legacy_group',
    'used_quota',
    'normalized_used_quota',
    'request_count',
    'wallet_risk',
    'transfer_history',
    'checkin_history',
    'topup_summary',
    'referral_rewards',
    'referral_counts',
    'referral_history',
    'deleted_at',
    'last_login_at',
    'oauth_bindings',
    'assistant_profile',
    'assistant_conversations',
    'assistant_violations',
    'permission_matrix',
    'user_detail',
  ],
  unavailable_write_actions: [
    'update',
    'delete',
    'enable',
    'promote',
    'demote',
    'adjust_money',
    'reset_onboarding',
    'normal_ban',
    'ban_abuse',
    'restore_referral',
    'inviter_penalty',
    'revoke_rewards',
    'unbind',
    'reset_passkey',
    'reset_2fa',
    'assistant_policy',
    'reset_assistant_violations',
    'subscription_mutations',
    'account_action_requests',
  ],
} as const

const encoder = new TextEncoder()
// Unicode mode treats valid surrogate pairs as one astral code point; only lone surrogates match.
const validUnicode = (value: string) => !/[\ud800-\udfff]/u.test(value)
const text = z.string().max(65536).refine(validUnicode)
const id = z
  .string()
  .regex(/^[1-9][0-9]*$/)
  .max(64)
const safeInteger = z.number().int().safe()
const total = safeInteger.nonnegative()
const hasControls = (value: string) =>
  [...value].some((character) => {
    const code = character.charCodeAt(0)
    return code <= 31 || (code >= 127 && code <= 159)
  })
const group = z
  .string()
  .refine(
    (value) =>
      validUnicode(value) &&
      [...value].length >= 1 &&
      [...value].length <= 64 &&
      encoder.encode(value).length <= 256 &&
      !hasControls(value)
  )
const units = z
  .string()
  .refine(
    (value) =>
      value.length <= 17 &&
      /^(?:0|[1-9][0-9]*|-[1-9][0-9]*)$/.test(value) &&
      BigInt(value) >= -9007199254740991n &&
      BigInt(value) <= 9007199254740991n
  )
const magnitude = units.refine((value) => !value.startsWith('-'))
// Detail statistics are decimal BIGINT strings, independently of the older
// wallet and public numeric projections' JavaScript-safe amount contract.
const statisticUnits = z
  .string()
  .refine(
    (value) =>
      value.length <= 20 &&
      /^(?:0|[1-9][0-9]*|-[1-9][0-9]*)$/.test(value) &&
      BigInt(value) >= -9223372036854775808n &&
      BigInt(value) <= 9223372036854775807n
  )
const statisticCount = statisticUnits.refine((value) => !value.startsWith('-'))

// Aggregated actor usage is unsigned u128; original source counters remain i64.
const statisticUsageCount = z
  .string()
  .refine(
    (value) =>
      value.length <= 39 &&
      /^(?:0|[1-9][0-9]*)$/.test(value) &&
      BigInt(value) <= 340282366920938463463374607431768211455n
  )

function utf8Compare(left: string, right: string): number {
  const a = encoder.encode(left)
  const b = encoder.encode(right)
  for (let index = 0; index < Math.min(a.length, b.length); index++) {
    if (a[index] !== b[index]) return a[index] - b[index]
  }
  return a.length - b.length
}
function uniqueCOrder(values: string[]): boolean {
  return values.every(
    (value, index) => index === 0 || utf8Compare(values[index - 1], value) < 0
  )
}
const groups = z.array(group).refine(uniqueCOrder)
const exactStrings = (expected: readonly string[]) =>
  z
    .array(z.string())
    .refine(
      (values) =>
        values.length === expected.length &&
        values.every((value, index) => value === expected[index])
    )

export const nativeUsersCapabilitiesSchema = z
  .object({
    filters: exactStrings(NATIVE_USERS_CAPABILITIES.filters),
    sorts: exactStrings(NATIVE_USERS_CAPABILITIES.sorts),
    implemented_write_actions: exactStrings(
      NATIVE_USERS_CAPABILITIES.implemented_write_actions
    ),
    unavailable_projections: exactStrings(
      NATIVE_USERS_CAPABILITIES.unavailable_projections
    ),
    unavailable_write_actions: exactStrings(
      NATIVE_USERS_CAPABILITIES.unavailable_write_actions
    ),
  })
  .strict()

export const nativeWalletSchema = z.discriminatedUnion('status', [
  z
    .object({
      status: z.literal('available'),
      unit: z.literal('core_credit'),
      available_units: units,
      wallet_units: magnitude,
      // Core now projects these independently; older nodes omit both.
      sales_credit_units: magnitude.optional(),
      transferable_units: magnitude.optional(),
      reserved_units: magnitude,
      debt_units: magnitude,
      money_basis: z.literal('unknown'),
      money_available: z.literal(false),
      currency: z.null(),
      provenance: z
        .object({
          reader: z.literal('financial_profile.read_wallet.v1'),
          user_id: id,
          personal_account_id: id,
        })
        .strict(),
    })
    .strict(),
  z
    .object({
      status: z.literal('unavailable'),
      code: z.enum([
        'WALLET_SUBJECT_UNAVAILABLE',
        'WALLET_PROJECTION_UNAVAILABLE',
      ]),
    })
    .strict(),
])

export const nativeUserTeamSchema = z
  .object({
    id,
    account_id: id,
    name: text,
    role: z.enum(['owner', 'admin', 'member']),
    can_spend: z.boolean(),
  })
  .strict()
export type NativeUserTeam = z.infer<typeof nativeUserTeamSchema>

export const nativeUserSchema = z
  .object({
    id,
    personal_account_id: id,
    teams: z.array(nativeUserTeamSchema),
    auth_version: id,
    profile_available: z.boolean(),
    username: text.nullable(),
    display_name: text.nullable(),
    email: text.nullable(),
    platform_role: z.enum(['user', 'admin', 'superadmin']),
    role: z.union([z.literal(1), z.literal(10), z.literal(100)]),
    active: z.boolean(),
    status: z.union([z.literal(1), z.literal(2)]),
    account_active: z.boolean(),
    identity_origin: z.literal('history_only').optional(),
    groups,
    core_account_created_at_unix_ms: safeInteger,
    registered_at_unix_ms: safeInteger.nullable(),
    wallet: nativeWalletSchema,
  })
  .strict()
  .superRefine((row, context) => {
    const role = { user: 1, admin: 10, superadmin: 100 }[row.platform_role]
    if (row.role !== role || row.status !== (row.active ? 1 : 2)) {
      context.addIssue({
        code: 'custom',
        message: 'Inconsistent identity projection',
      })
    }
    if (
      row.identity_origin === 'history_only' &&
      (row.active || row.account_active || row.platform_role !== 'user')
    ) {
      context.addIssue({
        code: 'custom',
        message: 'Inconsistent history-only identity',
      })
    }
    if (
      !row.profile_available &&
      [row.username, row.display_name, row.email].some(
        (value) => value !== null
      )
    ) {
      context.addIssue({
        code: 'custom',
        message: 'Unavailable profile has fields',
      })
    }
    if (
      row.wallet.status === 'available' &&
      (!row.active ||
        !row.account_active ||
        row.wallet.provenance.user_id !== row.id ||
        row.wallet.provenance.personal_account_id !== row.personal_account_id)
    ) {
      context.addIssue({ code: 'custom', message: 'Wallet subject mismatch' })
    }
  })

const usageMagnitude = (value: string) =>
  value.length <= 39 && /^(?:0|[1-9][0-9]*)$/.test(value)
const exactUsageMagnitude = z.string().refine(usageMagnitude)

export const nativeUserUsageSchema = z.discriminatedUnion('status', [
  z
    .object({
      status: z.literal('available'),
      unit: z.literal('core_credit'),
      scope: z.literal('actor_personal_usage'),
      historical_imports_included: z.literal(false),
      settled_requests: exactUsageMagnitude,
      pending_requests: exactUsageMagnitude,
      gross_settled_units: exactUsageMagnitude,
      refunded_units: exactUsageMagnitude,
      net_consumption_units: exactUsageMagnitude,
      personal_wallet_consumption_units: exactUsageMagnitude,
      team_wallet_consumption_units: exactUsageMagnitude,
      subscription_consumption_units: exactUsageMagnitude,
      sponsored_consumption_units: exactUsageMagnitude,
    })
    .strict()
    .refine((value) => {
      const amounts = [
        value.gross_settled_units,
        value.refunded_units,
        value.net_consumption_units,
        value.personal_wallet_consumption_units,
        value.team_wallet_consumption_units,
        value.subscription_consumption_units,
        value.sponsored_consumption_units,
      ]
      if (!amounts.every(usageMagnitude)) return false
      const [gross, refunded, net, personal, team, subscription, sponsored] =
        amounts.map((amount) => BigInt(amount))
      return (
        gross - refunded === net &&
        personal + team + subscription + sponsored === net
      )
    }, 'Inconsistent usage totals'),
  z
    .object({
      status: z.literal('unavailable'),
      code: z.literal('USAGE_PROJECTION_UNAVAILABLE'),
    })
    .strict(),
])

export const nativeUserStatisticsSchema = z
  .object({
    user_id: id,
    personal_account_id: id,
    usage: z.discriminatedUnion('status', [
      z
        .object({
          status: z.literal('available'),
          scope: z.literal('actor_settled_and_complete_history'),
          requests: statisticUsageCount,
          tokens: statisticUsageCount,
          credits: statisticUsageCount.nullable(),
          model_count: statisticUsageCount,
          unit: z.literal('credit_500k_usd'),
          credits_per_usd: z.literal(500000),
          pricing_available: z.boolean(),
          history_source: z.enum(['quota_aggregates', 'log_records']),
          observed_at_unix_ms: safeInteger,
        })
        .strict(),
      z.object({ status: z.literal('unavailable') }).strict(),
    ]),
    historical_counters: z.discriminatedUnion('status', [
      z
        .object({
          status: z.literal('available'),
          unit: z.literal('legacy_raw_units'),
          used_quota: statisticUnits,
          request_count: statisticUnits,
          affiliate_rewards: statisticUnits,
          observed_at_unix_ms: safeInteger,
        })
        .strict(),
      z.object({ status: z.literal('not_imported') }).strict(),
      z.object({ status: z.literal('unavailable') }).strict(),
    ]),
    referrals: z
      .object({
        invited_users: statisticCount.nullable(),
        invitation_scope: z.literal('recorded_native_and_imported_bindings'),
        affiliate_balance_units: statisticUnits.nullable(),
        unit: z.literal('core_credit'),
        money_basis: z.literal('unknown'),
        reviewed_rewards: z
          .object({
            scope: z.literal('reviewed_history_and_later_settlements'),
            granted_credits: statisticCount,
            unit: z.literal('credit_500k_usd'),
            credits_per_usd: z.literal(500000),
          })
          .strict()
          .nullable(),
      })
      .strict(),
  })
  .strict()
  .refine(
    ({ usage }) =>
      usage.status !== 'available' ||
      usage.pricing_available === (usage.credits !== null),
    'Inconsistent usage pricing'
  )

export const nativeUserDetailSchema = z
  .object({
    version: z.literal(1),
    user: nativeUserSchema,
    usage: nativeUserUsageSchema,
    // Native servers may expose receipt-based personal usage before statistics.
    statistics: nativeUserStatisticsSchema.optional(),
  })
  .strict()
  .refine(
    ({ user, statistics }) =>
      !statistics ||
      (statistics.user_id === user.id &&
        statistics.personal_account_id === user.personal_account_id &&
        (user.wallet.status === 'available' ||
          statistics.referrals.affiliate_balance_units === null)),
    'Statistics subject mismatch'
  )

export const nativeUsersResponseSchema = z
  .object({
    version: z.literal(1),
    items: z.array(nativeUserSchema).max(100),
    total,
    page: safeInteger.min(1).max(100000),
    page_size: safeInteger.min(1).max(100),
    capabilities: nativeUsersCapabilitiesSchema,
  })
  .strict()
  .refine(
    (value) =>
      value.items.length <= value.page_size &&
      value.items.length <=
        Math.max(0, value.total - (value.page - 1) * value.page_size) &&
      new Set(value.items.map((row) => row.id)).size === value.items.length
  )

export const nativeGroupsResponseSchema = z
  .object({
    version: z.literal(1),
    items: groups,
    total,
    page: safeInteger.min(1).max(100000),
    page_size: safeInteger.min(1).max(100),
    source: z.literal('enabled_explicit_user_routing_grants'),
  })
  .strict()
  .refine(
    (value) =>
      value.items.length <= value.page_size &&
      value.items.length <=
        Math.max(0, value.total - (value.page - 1) * value.page_size)
  )

export type NativeUser = z.infer<typeof nativeUserSchema>
export type NativeUserDetail = z.infer<typeof nativeUserDetailSchema>
export type NativeUserUsage = z.infer<typeof nativeUserUsageSchema>
export type NativeUserStatistics = z.infer<typeof nativeUserStatisticsSchema>
export type NativeWallet = z.infer<typeof nativeWalletSchema>
export type NativeUsersResponse = z.infer<typeof nativeUsersResponseSchema>
export type NativeGroupsResponse = z.infer<typeof nativeGroupsResponseSchema>
export type NativeUsersSort = (typeof NATIVE_USERS_CAPABILITIES.sorts)[number]
export type NativeUsersQuery = {
  keyword: string
  group: string
  team_id: string
  role: '' | 'user' | 'admin' | 'superadmin'
  status: '' | 'active' | 'disabled'
  page: number
  page_size: number
  sort_by: NativeUsersSort
  sort_order: 'asc' | 'desc'
}
export const DEFAULT_NATIVE_USERS_QUERY: NativeUsersQuery = {
  keyword: '',
  group: '',
  team_id: '',
  role: '',
  status: '',
  page: 1,
  page_size: 20,
  sort_by: 'id',
  sort_order: 'desc',
}

export function nativeUsersQuery(value: NativeUsersQuery): NativeUsersQuery {
  const expected = Object.keys(DEFAULT_NATIVE_USERS_QUERY)
  if (
    typeof value !== 'object' ||
    value === null ||
    Array.isArray(value) ||
    Object.keys(value).length !== expected.length ||
    expected.some((key) => !Object.hasOwn(value, key)) ||
    typeof value.keyword !== 'string' ||
    typeof value.group !== 'string' ||
    typeof value.team_id !== 'string' ||
    (value.team_id !== '' && !id.safeParse(value.team_id).success) ||
    !validUnicode(value.keyword) ||
    encoder.encode(value.keyword.trim()).length > 256 ||
    hasControls(value.keyword) ||
    (value.group !== '' && !group.safeParse(value.group).success) ||
    !['', 'user', 'admin', 'superadmin'].includes(value.role) ||
    !['', 'active', 'disabled'].includes(value.status) ||
    !Number.isSafeInteger(value.page) ||
    value.page < 1 ||
    value.page > 100000 ||
    !Number.isSafeInteger(value.page_size) ||
    value.page_size < 1 ||
    value.page_size > 100 ||
    !(NATIVE_USERS_CAPABILITIES.sorts as readonly string[]).includes(
      value.sort_by
    ) ||
    !['asc', 'desc'].includes(value.sort_order)
  ) {
    throw new NativeUsersFailure('invalid_query')
  }
  return { ...value, keyword: value.keyword.trim() }
}
