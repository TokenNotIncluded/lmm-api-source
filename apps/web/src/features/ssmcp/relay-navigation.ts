/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { sanitizeAuthRedirect } from '@/features/auth/lib/auth-redirect'
import { WALLET_PRODUCT_ID } from '@/features/store/wallet-product'
import { getWalletTopupPrefill } from '@/features/wallet/lib/topup-link'

export function relayAuthTarget(
  href: string,
  origin: string,
  homePath: '/ssmcp' | '/ssmcp-preview' = '/ssmcp'
) {
  if (homePath === '/ssmcp-preview') return homePath
  // A pickup link stays out of the sign-in URL. Buyers can reopen it in orders.
  if (href.startsWith('/store/claim/')) return '/store/orders'
  return sanitizeAuthRedirect(href, origin, 'ssmcp') ?? homePath
}

export function relayWalletRedirect(path: string, search: string) {
  const params = new URLSearchParams(search)
  // A provider return may only resume the current login's saved checkout.
  const returning = path === '/store/payment' || params.has('pay')
  if (!returning && params.get('show_history') === 'true') {
    return { to: '/store/orders', replace: true } as const
  }
  const amount = returning ? null : getWalletTopupPrefill(search)
  return {
    to: '/store/products/$productId',
    params: { productId: WALLET_PRODUCT_ID },
    search: amount ? { topup_amount: amount } : undefined,
    replace: true,
  } as const
}
