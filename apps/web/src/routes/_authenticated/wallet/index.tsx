/*
Copyright (C) 2023-2026 QuantumNous

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program. If not, see <https://www.gnu.org/licenses/>.

For commercial licensing, please contact support@quantumnous.com
*/
import { createFileRoute, redirect, useLocation } from '@tanstack/react-router'
import { z } from 'zod'

import { WALLET_PRODUCT_ID } from '@/features/store/wallet-product'
import { Wallet } from '@/features/wallet'
import {
  getWalletPaymentReturn,
  getWalletTopupPrefill,
  parseWalletTopupAmount,
} from '@/features/wallet/lib/topup-link'

const walletSearchSchema = z.object({
  show_history: z.boolean().optional(),
  tab: z.enum(['recharge', 'topup']).optional().catch(undefined),
  pay: z.enum(['return', 'cancel']).optional().catch(undefined),
  topup_amount: z.preprocess(
    parseWalletTopupAmount,
    z.number().int().min(1).max(1_000_000).optional()
  ),
})

export const Route = createFileRoute('/_authenticated/wallet/')({
  beforeLoad: ({ search, location }) => {
    // The router parses JSON numbers such as 1e3. Old amount links must
    // contain exactly one plain integer before they may prefill a form.
    const rawSearch =
      typeof window !== 'undefined' &&
      window.location.pathname === location.pathname
        ? window.location.search
        : location.searchStr
    // A callback flag is only navigation context, never a payment instruction.
    // Keep it on the wallet and do not prefill amounts or act on other flags.
    if (new URLSearchParams(rawSearch).has('pay')) return
    if (search.pay || search.show_history) return
    const amount = getWalletTopupPrefill(rawSearch, search.topup_amount)
    if (amount) {
      throw redirect({
        to: '/store/products/$productId',
        params: { productId: WALLET_PRODUCT_ID },
        search: { topup_amount: amount },
        replace: true,
      })
    }
    if (search.tab || location.hash === 'wallet-checkout') {
      throw redirect({ to: '/store', replace: true })
    }
  },
  component: RouteComponent,
  validateSearch: walletSearchSchema,
})

function RouteComponent() {
  const { show_history } = Route.useSearch()
  const rawSearch = useLocation({ select: (location) => location.searchStr })
  const paymentReturn = getWalletPaymentReturn(rawSearch)
  return (
    <Wallet
      initialShowHistory={!paymentReturn && show_history}
      paymentReturn={paymentReturn}
    />
  )
}
