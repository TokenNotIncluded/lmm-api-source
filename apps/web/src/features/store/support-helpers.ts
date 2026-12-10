/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */

import type { SupportRole } from './support-api'

export interface SupportSearch {
  role: SupportRole
  tab: 'messages' | 'customers'
  product?: string
  order?: string
  conversation?: string
}

export function parseSupportSearch(
  raw: Record<string, unknown>
): SupportSearch {
  const id = (value: unknown, max: number) =>
    typeof value === 'string' &&
    value.length <= max &&
    /^[a-zA-Z0-9-]+$/.test(value)
      ? value
      : undefined
  return {
    role: raw.role === 'seller' ? 'seller' : 'buyer',
    tab: raw.tab === 'customers' ? 'customers' : 'messages',
    product: id(raw.product, 36),
    order: id(raw.order, 64),
    conversation: id(raw.conversation, 64),
  }
}

export function storeSupportHref(input: Partial<SupportSearch> = {}): string {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(input)) {
    if (value) params.set(key, value)
  }
  const query = params.toString()
  return `/store/support${query ? `?${query}` : ''}`
}

export interface SupportDraft {
  text: string
  attempt?: { body: string; key: string }
}

// Retain the key after a lost response. A changed message gets a new key.
export function supportMessageAttempt(
  draft: SupportDraft,
  makeKey: () => string = () => crypto.randomUUID()
) {
  const body = draft.text.trim()
  if (!body || [...body].length > 4000) {
    throw new Error('Check the message length.')
  }
  return draft.attempt?.body === body ? draft.attempt : { body, key: makeKey() }
}
