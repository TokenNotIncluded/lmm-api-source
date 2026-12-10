/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { createFileRoute, type SearchSchemaInput } from '@tanstack/react-router'

import { StoreProductPage } from '@/features/store/product-page'
import { parseWalletTopupAmount } from '@/features/wallet/lib/topup-link'

export const Route = createFileRoute('/store/products/$productId')({
  validateSearch: (
    search: SearchSchemaInput & {
      owner_preview?: unknown
      variant_id?: unknown
      quantity?: unknown
      cart_item_id?: unknown
      topup_amount?: unknown
    }
  ) => ({
    topup_amount: parseWalletTopupAmount(search.topup_amount),
    owner_preview:
      search.owner_preview === true || search.owner_preview === 'true',
    variant_id:
      typeof search.variant_id === 'string' &&
      /^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/.test(search.variant_id)
        ? search.variant_id
        : undefined,
    quantity:
      Number.isSafeInteger(Number(search.quantity)) &&
      Number(search.quantity) > 0 &&
      Number(search.quantity) <= 1000
        ? Number(search.quantity)
        : 1,
    cart_item_id:
      typeof search.cart_item_id === 'string' &&
      /^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/.test(search.cart_item_id)
        ? search.cart_item_id
        : undefined,
  }),
  component: Page,
})

function Page() {
  const { productId } = Route.useParams()
  const { owner_preview, variant_id, quantity, cart_item_id } =
    Route.useSearch()
  return (
    <StoreProductPage
      id={productId}
      ownerPreview={owner_preview}
      initialVariantId={variant_id}
      initialQuantity={quantity}
      cartItemId={cart_item_id}
    />
  )
}
