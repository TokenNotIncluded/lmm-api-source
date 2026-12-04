/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { z } from 'zod'

import {
  CommerceFailure,
  commerceRequest,
  exactUnits,
  nativeId,
  nativeToken,
  operationKey,
  positiveUnits,
  type CommerceScope,
} from '@/features/commerce/native-client'

export const campaignSpecSchema = z
  .object({
    kind: z.enum(['redemption', 'checkin', 'envelope']),
    title: z.string().trim().min(1).max(160),
    award_units: positiveUnits,
    budget_units: positiveUnits,
    max_claims: z.number().int().min(1).max(1000000),
    max_claims_per_user: z.number().int().min(1).max(10000),
    starts_at: z.number().int().nonnegative(),
    ends_at: z.number().int().positive(),
    enabled: z.boolean(),
  })
  .strict()
export type CampaignSpec = z.infer<typeof campaignSpecSchema>
export const campaignSchema = z
  .object({
    id: nativeToken,
    revision: nativeId,
    spec: campaignSpecSchema,
    spent_units: exactUnits,
    reserved_units: exactUnits,
    claims: z.number().int().nonnegative(),
    reserved_claims: z.number().int().nonnegative(),
  })
  .strict()
export type NativeCampaign = z.infer<typeof campaignSchema>
export const rewardSchema = z
  .object({
    id: nativeToken,
    campaign_id: nativeToken,
    amount_units: positiveUnits,
    journal_id: nativeId,
    claimed_at: z.number().int().positive(),
  })
  .strict()
export type NativeReward = z.infer<typeof rewardSchema>
const base = '/core/v1/promotions'

export async function listCampaigns(scope: CommerceScope) {
  return (
    await commerceRequest(
      scope,
      'get',
      `${base}/campaigns`,
      z.object({
        contract: z.literal('core.promotions.v1'),
        campaigns: z.array(campaignSchema),
      })
    )
  ).campaigns
}
export async function claimCampaign(
  scope: CommerceScope,
  campaign: NativeCampaign,
  operation_key: string
) {
  if (campaign.spec.kind !== 'checkin') {
    throw new CommerceFailure('PROMOTION_INVALID', false)
  }
  operationKey.parse(operation_key)
  const result = await commerceRequest(
    scope,
    'post',
    `${base}/campaigns/${campaign.id}/checkin`,
    rewardSchema,
    { operation_key }
  )
  if (
    result.campaign_id !== campaign.id ||
    result.amount_units !== campaign.spec.award_units
  ) {
    throw new CommerceFailure('INVALID_RESPONSE')
  }
  return result
}
export async function rewardHistory(scope: CommerceScope) {
  return (
    await commerceRequest(
      scope,
      'get',
      `${base}/history`,
      z.object({
        contract: z.literal('core.promotions.v1'),
        claims: z.array(rewardSchema),
      })
    )
  ).claims
}
