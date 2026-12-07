/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */

export const DEVREL_PAGE_SIZE = 20

export type GitHubAccountType = 'User' | 'Organization' | 'Bot'
export type DevRelProfileStatus = 'pending' | 'ready' | 'unavailable'

export interface DevRelSearch {
  q?: string
  login?: string
  company?: string
  location?: string
  type?: string
  min_followers?: number | string
  max_followers?: number | string
  min_repos?: number | string
  max_repos?: number | string
  created_from?: string
  created_to?: string
  profile?: string
  after?: number | string
  generation?: string
  user?: number | string
}

export interface DevRelUser {
  github: {
    id: number
    login: string
    type: GitHubAccountType
    avatar_url: string | null
    html_url: string
    name: string | null
    bio: string | null
    company: string | null
    location: string | null
    blog: string | null
    public_repos: number | null
    public_gists: number | null
    followers: number | null
    following: number | null
    created_at: string | null
    updated_at: string | null
  }
  meta: {
    status: DevRelProfileStatus
    source_url: string
    checked_at: string | null
    fetched_at: string | null
    etag: string | null
  }
}

export interface DevRelDirectoryResponse {
  schema: 1
  generation: string
  generated_at: string | null
  counts: {
    indexed: number
    ready: number
    pending: number
    unavailable: number
  }
  sync: {
    discovery_since: number
    refresh_after_id: number
    reconcile_since: number
    caught_up_at: string | null
    last_success_at: string | null
    retry_after: string | number | null
  }
  users: DevRelUser[]
  has_more: boolean
  next_after: number | null
  scanned_buckets: number
  partial: boolean
}

export interface DevRelUserResponse {
  schema: 1
  generation: string
  user: DevRelUser
}

export interface DevRelPageCursor {
  after?: number
  generation?: string
}

export const devRelFilterNames = [
  'q', 'login', 'company', 'location', 'type',
  'min_followers', 'max_followers', 'min_repos', 'max_repos',
  'created_from', 'created_to', 'profile',
] as const

export type DevRelFilterName = (typeof devRelFilterNames)[number]
export type DevRelDraft = Record<DevRelFilterName, string>
export type DevRelValidationIssue =
  | 'invalidNumber'
  | 'invalidDate'
  | 'invalidNumberRange'
  | 'invalidDateRange'
  | 'invalidSelection'
  | 'invalidPage'
  | 'invalidUser'

const numericFilters = ['min_followers', 'max_followers', 'min_repos', 'max_repos'] as const

function text(value: unknown): string | undefined {
  if (typeof value !== 'string') return undefined
  return value.trim() || undefined
}

function nonnegativeInteger(value: unknown): number | undefined {
  if (typeof value === 'string' && !/^\d+$/.test(value.trim())) return undefined
  if (typeof value !== 'string' && typeof value !== 'number') return undefined
  const number = Number(value)
  return Number.isSafeInteger(number) && number >= 0 ? number : undefined
}

export function isDevRelDate(value: unknown): value is string {
  if (typeof value !== 'string' || !/^\d{4}-\d{2}-\d{2}$/.test(value)) return false
  const date = new Date(`${value}T00:00:00.000Z`)
  return Number.isFinite(date.getTime()) && date.toISOString().slice(0, 10) === value
}

/** Canonical, shareable filters. Unknown URL fields never reach the API. */
export function parseDevRelSearch(input: unknown): DevRelSearch {
  const raw = input && typeof input === 'object' && !Array.isArray(input)
    ? input as Record<string, unknown>
    : {}
  const result: DevRelSearch = {}
  for (const key of ['q', 'login', 'company', 'location'] as const) {
    const value = text(raw[key])
    if (value) result[key] = value
  }
  if (text(raw.type)) result.type = text(raw.type)
  for (const key of numericFilters) {
    const rawValue = raw[key]
    if (rawValue === undefined || rawValue === null || (typeof rawValue === 'string' && !rawValue.trim())) continue
    result[key] = nonnegativeInteger(rawValue) ?? (text(rawValue) || String(rawValue))
  }
  for (const key of ['created_from', 'created_to'] as const) {
    const value = text(raw[key])
    if (value) result[key] = value
  }
  if (text(raw.profile)) result.profile = text(raw.profile)
  if (text(raw.generation)) result.generation = text(raw.generation)
  for (const key of ['after', 'user'] as const) {
    const rawValue = raw[key]
    if (rawValue === undefined || rawValue === null || (typeof rawValue === 'string' && !rawValue.trim())) continue
    result[key] = nonnegativeInteger(rawValue) ?? (text(rawValue) || String(rawValue))
  }
  return result
}

export function devRelFilters(search: DevRelSearch): Omit<DevRelSearch, 'user' | 'after' | 'generation'> {
  const { user: _user, after: _after, generation: _generation, ...filters } = parseDevRelSearch(search)
  return filters
}

export function devRelFilterKey(search: DevRelSearch): string {
  return JSON.stringify(devRelFilters(search))
}

export function devRelDraft(search: DevRelSearch): DevRelDraft {
  const parsed = parseDevRelSearch(search)
  return Object.fromEntries(devRelFilterNames.map((name) => [name, String(parsed[name] ?? '')])) as DevRelDraft
}

export function validateDevRelDraft(draft: DevRelDraft): DevRelValidationIssue | undefined {
  for (const key of numericFilters) {
    if (draft[key].trim() && nonnegativeInteger(draft[key]) === undefined) return 'invalidNumber'
  }
  for (const key of ['created_from', 'created_to'] as const) {
    if (draft[key].trim() && !isDevRelDate(draft[key].trim())) return 'invalidDate'
  }
  if ((draft.type && !['User', 'Organization', 'Bot'].includes(draft.type))
    || (draft.profile && !['ready', 'pending'].includes(draft.profile))) return 'invalidSelection'
  const parsed = parseDevRelSearch(draft)
  if ((typeof parsed.min_followers === 'number' && typeof parsed.max_followers === 'number' && parsed.min_followers > parsed.max_followers)
    || (typeof parsed.min_repos === 'number' && typeof parsed.max_repos === 'number' && parsed.min_repos > parsed.max_repos)) {
    return 'invalidNumberRange'
  }
  if (parsed.created_from && parsed.created_to && parsed.created_from > parsed.created_to) return 'invalidDateRange'
  return undefined
}

export function validateDevRelSearch(search: DevRelSearch): DevRelValidationIssue | undefined {
  const filterIssue = validateDevRelDraft(devRelDraft(search))
  if (filterIssue) return filterIssue
  if (search.after !== undefined && (typeof search.after !== 'number' || !Number.isSafeInteger(search.after)
    || search.after < 0 || (search.after > 0 && !search.generation))) return 'invalidPage'
  if (search.user !== undefined && (typeof search.user !== 'number' || !Number.isSafeInteger(search.user) || search.user <= 0)) {
    return 'invalidUser'
  }
  return undefined
}

export function devRelPageCursor(search: DevRelSearch): DevRelPageCursor {
  return {
    ...(typeof search.after === 'number' ? { after: search.after } : {}),
    ...(search.generation ? { generation: search.generation } : {}),
  }
}

/** Missing GitHub metadata must not look like an observed zero. */
export function formatDevRelMetric(value: number | null | undefined, locale = 'en'): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return '—'
  try {
    return new Intl.NumberFormat(locale).format(value)
  } catch {
    return new Intl.NumberFormat('en').format(value)
  }
}

export function safeDevRelUrl(value: string | null | undefined): string | undefined {
  if (!value) return undefined
  try {
    const url = new URL(value)
    if ((url.protocol !== 'http:' && url.protocol !== 'https:') || url.username || url.password) return undefined
    return url.href
  } catch {
    return undefined
  }
}

export function nextDevRelPage(page: DevRelDirectoryResponse): DevRelPageCursor | undefined {
  if (!page.has_more || page.next_after === null) return undefined
  return { after: page.next_after, generation: page.generation }
}


