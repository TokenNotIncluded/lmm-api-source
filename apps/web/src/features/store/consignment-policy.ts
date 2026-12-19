/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import type { StoreProduct } from './types'

export const CONSIGNMENT_TEMPLATE = 'card-key' as const

/** Existing legacy offers can be paused, retired, or fulfilled; new sales are for stocked codes. */
export function canOfferConsignment(
  product: Pick<StoreProduct, 'template' | 'variants'>
) {
  if (!product.variants?.length) {
    return product.template === CONSIGNMENT_TEMPLATE
  }
  const offered = product.variants.filter((variant) => variant.enabled)
  return (
    offered.length > 0 &&
    offered.every((variant) => variant.template === CONSIGNMENT_TEMPLATE)
  )
}
