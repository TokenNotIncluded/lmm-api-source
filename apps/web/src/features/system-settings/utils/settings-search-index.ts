/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.
*/
import type { TFunction } from 'i18next'
import type { ElementType } from 'react'

import { getSystemSettingsNavGroups } from '@/components/layout/config/system-settings.config'
import { ROLE } from '@/lib/roles'
import {
  canReadSystemSettingsPath,
  getSettingsBoundary,
} from '@/lib/system-settings-access'

import type { SystemOptionsResponse } from '../types'

/**
 * One jumpable destination inside `/system-settings/*`.
 *
 * `group` is the admin section shown in the sidebar ("Billing & Payment") and
 * `section` is the page inside it ("Quota Settings"). Both are localized
 * strings, so the index has to be rebuilt when the interface language changes.
 */
export type SettingsSearchEntry = {
  group: string
  section: string
  url: string
  /** Extra search terms, lowercased. */
  keywords: string[]
  /** Localized labels only, never option names or values from the server. */
  fields?: string[]
  matchedField?: string
}

export type SettingsSearchableGroup = SettingsSearchEntry & {
  /** Entries of the same admin section, for grouped rendering. */
  entries: SettingsSearchEntry[]
  icon?: ElementType
}

/**
 * Alternate terms an administrator is likely to type instead of the exact
 * label. Keyed by the stable `group/section` ids rather than the translated
 * titles so the index survives copy and translation changes.
 */
const SETTINGS_SYNONYMS: Record<string, readonly string[]> = {
  // Site & Branding
  'site/system-info': ['version', 'build', 'about', 'license'],
  'site/notice': ['banner', 'alert bar', 'maintenance notice'],
  'site/header-navigation': ['top nav', 'menu', 'links'],
  'site/sidebar-modules': ['modules', 'feature toggle', 'console modules'],
  'site/ai-directory': ['directory', 'listing', 'catalog'],
  'site/rss': ['rss', 'atom', 'feed', 'subscription', 'news'],
  'site/ai-directory-ads': ['ads', 'sponsored', 'advertising'],
  // Authentication
  'auth/basic-auth': ['login', 'signup', 'register', 'email verification'],
  'auth/oauth': ['github', 'google', 'sso', 'oidc', 'third party login'],
  'auth/passkey': ['webauthn', 'biometric', 'security key'],
  'auth/bot-protection': ['captcha', 'turnstile', 'spam', 'abuse'],
  'auth/custom-oauth': ['oidc', 'openid', 'identity provider', 'idp'],
  // Billing & Payment
  'billing/quota': ['credit', 'balance', 'new user gift', 'initial quota'],
  'billing/currency': [
    'exchange rate',
    'usd',
    'price display',
    'quota per unit',
  ],
  'billing/model-pricing': ['price', 'cost', 'per token', 'pricing'],
  'billing/group-pricing': ['rate', 'multiplier', 'group discount'],
  'billing/payment': [
    'stripe',
    'epay',
    'pancake',
    'waffo',
    'creem',
    'coinbase',
    'alipay',
    'wechat',
    'top up',
    'recharge',
  ],
  'billing/checkin': ['daily reward', 'check in', 'bonus'],
  // Models & Routing
  'models/global': ['model list', 'default model', 'global config'],
  'models/routing-reliability': ['failover', 'retry', 'fallback', 'timeout'],
  'models/gemini': ['google', 'vertex'],
  'models/claude': ['anthropic'],
  'models/grok': ['xai'],
  'models/channel-affinity': ['sticky', 'session', 'load balance'],
  // Security & Limits
  'security/market-ai-review': [
    'toolmarket',
    'store',
    'classifier',
    'market review',
  ],
  'security/rate-limit': ['throttle', 'rpm', 'tpm', 'request limit', 'burst'],
  'security/sensitive-words': [
    'blocklist',
    'filter',
    'moderation',
    'banned words',
  ],
  'security/moderation': [
    'openai',
    'moderation',
    'audit',
    'safety',
    'fine',
    'risk',
    'async',
  ],
  'security/advanced-security': [
    'audit',
    'moderation',
    'appeals',
    'deductions',
  ],
  'security/ip-access-routing': ['geo', 'country', 'allowlist', 'denylist'],
  'security/anti-relay': ['proxy', 'relay', 'referer', 'origin check'],
  'security/ssrf': [
    'internal network',
    'url validation',
    'server side request forgery',
  ],
  'security/token-limits': ['max tokens', 'context window', 'output limit'],
  // Console Content
  'content/dashboard': ['stats', 'charts', 'metrics'],
  'content/announcements': ['broadcast', 'message', 'release notes'],
  'content/api-info': ['base url', 'endpoint', 'api url'],
  'content/faq': ['help', 'questions', 'docs'],
  'content/uptime-kuma': ['status page', 'monitoring status'],
  'content/chat': ['presets', 'chat models', 'playground'],
  // Operations
  'operations/behavior': ['system settings', 'general', 'defaults'],
  'operations/alerts': ['monitoring', 'notification', 'webhook', 'incident'],
  'operations/email': ['smtp', 'mailer', 'email delivery'],
  'operations/worker': ['worker proxy', 'egress proxy'],
  'operations/hero-sms': ['sms', 'activation', 'phone verification'],
  'operations/logs': ['log retention', 'cleanup', 'purge'],
  'operations/performance': ['cache', 'tuning', 'throughput'],
  'operations/raw-json': ['json', 'advanced', 'raw config'],
  'operations/update-checker': ['upgrade', 'version check', 'self update'],
  'operations/scripts': ['automation', 'custom code', 'tasks'],
}

function sectionIdFromUrl(url: string): string | null {
  const query = url.split('?')[1]
  if (query) return new URLSearchParams(query).get('section')
  const segments = url.split('/').filter(Boolean)
  return segments.length > 2 ? (segments.at(-1) ?? null) : null
}

function normalize(value: string) {
  return value.normalize('NFKC').trim().toLowerCase()
}

// Reuse labels from the actual editors so a field search leads back to
// recognizable copy, even when the editor itself is lazy loaded.
function localizedFields(t: TFunction): Record<string, string[]> {
  return {
    'auth/custom-oauth': [t('OAuth callback URL'), t('Custom OAuth Providers')],
    'billing/currency': [t('USD Exchange Rate')],
    'billing/payment': [
      t('Wallet top-up presets'),
      t('Wallet payment methods'),
      t('Payment notification URL'),
      t('Payment return URL'),
      t('Epay Alipay'),
      t('Epay WeChat Pay'),
    ],
    'models/global': [
      t('Enable Request Passthrough'),
      t('Use the requested service tier'),
      t('ChatCompletions -> Responses Compatibility'),
      t('Keep-alive Ping'),
      t('Models that skip thinking suffix processing'),
    ],
    'models/routing-reliability': [
      t('Channel health checks'),
      t('Scheduled channel tests'),
      t('Channel test mode'),
      t('Probe interval (seconds)'),
      t('Retry Times'),
      t('Request retry'),
      t('Auto-retry status codes'),
      t('Auto-disable rules'),
      t('Auto-disable status codes'),
      t('Re-enable on success'),
      t('Failure keywords'),
    ],
    'models/channel-affinity': [
      t('Default TTL (seconds)'),
      t('Keep affinity when channel is disabled'),
      t('Switch affinity on success'),
      t('Model Regex'),
      t('Clear All Cache'),
    ],
    'security/rate-limit': [
      t('Enable Rate Limiting'),
      t('Shared group request limits'),
      t('Requests per user per window'),
      t('Fixed window (seconds)'),
    ],
    'security/ip-access-routing': [
      t('SSMCP edition for mainland China'),
      t('Routing rules'),
    ],
  }
}

/** Flatten the localized settings navigation into a searchable index. */
export function buildSettingsSearchIndex(
  t: TFunction,
  role: number = ROLE.SUPER_ADMIN,
  scope: 'core' | 'all' = 'core',
  options?: SystemOptionsResponse
): SettingsSearchableGroup[] {
  const fields = localizedFields(t)
  return getSystemSettingsNavGroups(t, role, scope, options)
    .flatMap((group) =>
      group.items.map((section) => {
        const entries: SettingsSearchEntry[] = (section.items ?? []).flatMap(
          (item) => {
            if (!item.url || !canReadSystemSettingsPath(role, item.url)) {
              return []
            }
            const boundary = getSettingsBoundary(item.url)
            const id = sectionIdFromUrl(item.url)
            const category = item.url.split('/')[2]?.split('?')[0]
            const key = id ? `${category}/${id}` : ''
            const synonyms = SETTINGS_SYNONYMS[key] ?? []
            return [
              {
                group: section.title,
                section: item.title,
                url: boundary?.canonical ?? item.url,
                fields: fields[key],
                keywords: [section.title, item.title, ...synonyms].map(
                  normalize
                ),
              },
            ]
          }
        )
        return {
          group: section.title,
          icon: section.icon,
          section: section.title,
          url: entries[0]?.url ?? '',
          keywords: [section.title].map(normalize),
          entries,
        }
      })
    )
    .filter((group) => group.entries.length > 0)
}

function matchTerm(
  entry: SettingsSearchEntry,
  needle: string
): { score: number; field?: string } {
  const section = normalize(entry.section)
  if (section.startsWith(needle)) return { score: 100 }
  if (section.includes(needle)) return { score: 70 }
  const field = entry.fields?.find((label) => normalize(label).includes(needle))
  if (field) return { score: 60, field }
  if (normalize(entry.group).includes(needle)) return { score: 50 }
  if (entry.keywords.some((keyword) => keyword.includes(needle))) {
    return { score: 30 }
  }
  if (entry.url.toLowerCase().includes(needle)) return { score: 20 }
  return { score: 0 }
}

/**
 * Rank the index for a free-text query, best match first.
 *
 * An empty query returns the whole index so the palette doubles as a browsable
 * table of contents.
 */
export function searchSettings(
  index: SettingsSearchableGroup[],
  query: string
): SettingsSearchableGroup[] {
  const phrase = normalize(query)
  if (!phrase) return index
  const words = phrase.split(/\s+/)
  const rank = (entry: SettingsSearchEntry) => {
    const exact = matchTerm(entry, phrase)
    if (exact.score || words.length === 1) return exact
    // All words must match the same destination, including mixed-language searches.
    let field: string | undefined
    for (const word of words) {
      const match = matchTerm(entry, word)
      if (!match.score) return exact
      field ??= match.field
    }
    return { score: 10, field }
  }
  return index
    .map((group) => {
      const scored = group.entries
        .map((entry) => ({ entry, ...rank(entry) }))
        .filter((item) => item.score > 0)
        .sort((a, b) => b.score - a.score)
      return { group, scored }
    })
    .filter((item) => item.scored.length > 0)
    .sort(
      (a, b) =>
        (b.scored[0]?.score ?? 0) - (a.scored[0]?.score ?? 0) ||
        a.group.section.localeCompare(b.group.section)
    )
    .map((item) => ({
      ...item.group,
      entries: item.scored.map(({ entry, field }) =>
        field ? { ...entry, matchedField: field } : entry
      ),
    }))
}

/** Total number of jumpable settings destinations. */
export function countSettingsEntries(index: SettingsSearchableGroup[]) {
  return index.reduce((total, group) => total + group.entries.length, 0)
}

export function settingsDestination(url: string) {
  const [to, query] = url.split('?')
  return {
    to,
    search: query ? Object.fromEntries(new URLSearchParams(query)) : undefined,
  }
}
