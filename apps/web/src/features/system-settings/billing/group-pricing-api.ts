/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { z } from 'zod'

import {
  getNativeConfiguration,
  nativeRequest,
  NATIVE_ROOT,
  type NativeConfiguration,
  type NativeRoutingScope,
  type NativeVersion,
} from '@/features/channels/native-api'

export type GroupEditor =
  | { operation: 'create' }
  | { operation: 'rename' | 'delete'; group: string; displayName: string }
  | {
      operation: 'set_enabled'
      group: string
      displayName: string
      enabled: boolean
    }

export type GroupChange =
  | { operation: 'create'; group: string; multiplier_ppm: number }
  | { operation: 'rename'; group: string; display_name: string }
  | { operation: 'delete'; group: string }
  | { operation: 'set_enabled'; group: string; enabled: boolean }

const path = `${NATIVE_ROOT}/groups`
const previewSchema = z.object({
  saved: z.literal(false),
  expected_version: z.object({ routing: z.number(), pricing: z.number() }),
  confirmation_digest: z.string().regex(/^[a-f0-9]{64}$/),
})
export function routingGroupDisplayName(
  config: NativeConfiguration,
  group: string
) {
  const labels = config.bindings.group_labels
  return labels && Object.hasOwn(labels, group) ? labels[group] : group
}

export async function saveRoutingGroup(
  scope: NativeRoutingScope,
  version: NativeVersion,
  change: GroupChange
) {
  const input = { expected_version: version, change }
  const preview = previewSchema.parse(
    await nativeRequest<unknown>(scope, 'POST', `${path}/preview`, input)
  )
  if (
    preview.expected_version.routing !== version.routing ||
    preview.expected_version.pricing !== version.pricing
  ) {
    throw new GroupPreviewError()
  }
  const result = await nativeRequest<{ version: NativeVersion }>(
    scope,
    'PUT',
    path,
    { ...input, confirmation_digest: preview.confirmation_digest }
  )
  try {
    const latest = await getNativeConfiguration(scope)
    const group = latest.routing.groups.find(
      ({ name }) => name === change.group
    )
    const label = routingGroupDisplayName(latest, change.group)
    const reflected =
      change.operation === 'create'
        ? !!group &&
          latest.bindings.official_prices?.group_multipliers_ppm[
            change.group
          ] === change.multiplier_ppm
        : change.operation === 'rename'
          ? !!group && label === change.display_name
          : change.operation === 'set_enabled'
            ? group?.enabled === change.enabled
            : !group
    if (
      reflected &&
      latest.version.routing >= result.version.routing &&
      latest.version.pricing >= result.version.pricing
    ) {
      return latest
    }
  } catch {
    // The write already committed. The caller can reload without replaying it.
  }
  throw new GroupReadbackError()
}

export class GroupPreviewError extends Error {}
export class GroupReadbackError extends Error {}
