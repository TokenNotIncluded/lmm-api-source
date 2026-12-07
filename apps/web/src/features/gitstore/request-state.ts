/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import type { AuthScope, PendingRequest, Product, Quote } from './types'

export function requestKey() { return crypto.randomUUID() }
export function utf8Bytes(value: string) { return new TextEncoder().encode(value).length }
export function creditAmount(value: string): number | null {
  if (!/^\d+$/.test(value.trim())) return null
  const amount = Number(value.trim())
  return Number.isSafeInteger(amount) && amount >= 0 ? amount : null
}
export function stockItems(value: string): string[] | null {
  const items = value.split(/\r?\n/).map((line) => line.trim()).filter(Boolean)
  return items.length > 0 && items.length <= 1000 && new Set(items).size === items.length &&
    items.every((item) => !item.includes('\0') && utf8Bytes(item) <= 32768) &&
    items.reduce((total, item) => total + utf8Bytes(item), 0) <= 1048576 ? items : null
}
export function currentQuote(quote: Quote, product: Product, quantity: number, method: string, now = Date.now()) {
  return quote.product_id === product.id && quote.quantity === quantity &&
    quote.payment_method === method && (method !== 'seller_epay' || quote.total?.amount === 0 || (quote.provider_currency === 'CNY' && Number.isSafeInteger(quote.provider_amount_minor) && quote.provider_amount_minor! >= 0)) && Boolean(quote.quote_id) && quote.expires_at * 1000 > now &&
    [quote.subtotal, quote.total, quote.fee, quote.seller_net].every((money) =>
      money?.unit === 'credits' && Number.isSafeInteger(money.amount) && money.amount >= 0)
}
export function checkoutURL(value?: string): string | null {
  if (!value) return null
  try {
    const url = new URL(value)
    return url.protocol === 'https:' && !url.username && !url.password ? url.href : null
  } catch { return null }
}
function storageKey(scope: AuthScope) { return `lmm-gitstore-request:${scope.userId}:${scope.sessionId}` }
export function loadPending(scope: AuthScope): PendingRequest | null {
  try {
    const raw = sessionStorage.getItem(storageKey(scope))
    if (!raw) return null
    const value = JSON.parse(raw) as PendingRequest
    if (typeof value.request_key !== 'string' || !/^[a-zA-Z0-9-]{16,80}$/.test(value.request_key)) return null
    if (value.kind === 'redeem') return { kind: 'redeem', request_key: value.request_key }
    if (value.kind !== 'order' || !value.order || !value.quote || !value.quote.total || value.order.request_key !== value.request_key ||
      typeof value.order.product_id !== 'string' || typeof value.order.quote_id !== 'string' ||
      typeof value.order.payment_method !== 'string' || !Number.isSafeInteger(value.order.quantity) || value.order.quantity < 1) return null
    return value
  } catch { return null }
}
export function savePending(scope: AuthScope, value: PendingRequest | null) {
  try {
    if (value) sessionStorage.setItem(storageKey(scope), JSON.stringify(value))
    else sessionStorage.removeItem(storageKey(scope))
  } catch {
    // State also remains in memory. The order history is the recovery authority.
  }
}
