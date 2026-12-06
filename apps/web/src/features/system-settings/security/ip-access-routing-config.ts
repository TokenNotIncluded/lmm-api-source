/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.
*/

import type { TFunction } from 'i18next'
import * as z from 'zod'

export const DEFAULT_IP_ACCESS_ROUTING_RULES = 'fallback: direct'

const MAX_RULES_LENGTH = 16 * 1024

export const createIPAccessRoutingSchema = (t: TFunction) =>
  z.object({
    IPAccessRoutingRules: z
      .string()
      .trim()
      .min(1, t('At least one routing rule is required.'))
      .refine(
        (value) => new TextEncoder().encode(value).length <= MAX_RULES_LENGTH,
        t('Routing rules cannot exceed 16384 bytes.')
      ),
  })

export type IPAccessRoutingFormValues = z.infer<
  ReturnType<typeof createIPAccessRoutingSchema>
>

export function normalizeIPAccessRoutingRules(value: string) {
  return value.replaceAll('\r\n', '\n').replaceAll('\r', '\n').trim()
}

export function createRegionRoutingRules(
  input: string,
  mode: 'allow' | 'block',
  unknown: 'direct' | 'reject'
): string | null {
  const codes = [
    ...new Set(
      input
        .toUpperCase()
        .split(/[,\s]+/u)
        .filter(Boolean)
    ),
  ]
  if (
    codes.length === 0 ||
    codes.length > 64 ||
    codes.some((code) => !/^[A-Z]{2}$/.test(code))
  ) {
    return null
  }
  const action = mode === 'allow' ? 'direct' : 'reject'
  const fallback = mode === 'allow' ? 'reject' : 'direct'
  return [
    `unknown-country: ${unknown}`,
    `ip(${codes.map((code) => `geoip:${code}`).join(', ')}) -> ${action}`,
    `fallback: ${fallback}`,
  ].join('\n')
}

const chinaSsmcpRule = 'ip(geoip:CN) -> ssmcp-only'
const chinaSsmcpMatcher = /^(?:ip|dip)\(geoip:cn\)\s*->\s*ssmcp-only$/i
const ruleText = (line: string) => line.split('#', 1)[0].trim()

export function hasChinaSsmcpEdition(value: string) {
  return value
    .split('\n')
    .some((line) => chinaSsmcpMatcher.test(ruleText(line)))
}

export function setChinaSsmcpEdition(value: string, enabled: boolean) {
  const normalized = normalizeIPAccessRoutingRules(value)
  if (hasChinaSsmcpEdition(normalized) === enabled) return normalized

  const lines = (normalized || DEFAULT_IP_ACCESS_ROUTING_RULES).split('\n')
  if (!enabled) {
    const remaining = lines.filter(
      (line) => !chinaSsmcpMatcher.test(ruleText(line))
    )
    const hasRules = remaining.some((line) =>
      /->|^fallback:/.test(ruleText(line))
    )
    if (hasRules) return remaining.join('\n')
    const end = remaining.findIndex((line) => ruleText(line) === '}')
    remaining.splice(
      end < 0 ? remaining.length : end,
      0,
      DEFAULT_IP_ACCESS_ROUTING_RULES
    )
    return remaining.join('\n')
  }

  // Explicit IP rules before the first country rule keep their precedence.
  const before = lines.findIndex((line) =>
    /geoip:|^fallback:|^}/.test(ruleText(line))
  )
  lines.splice(before < 0 ? lines.length : before, 0, chinaSsmcpRule)
  return lines.join('\n')
}
