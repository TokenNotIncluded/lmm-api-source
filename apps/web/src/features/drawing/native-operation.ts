/*
Copyright (C) 2026 LIghtJUNction
SPDX-License-Identifier: AGPL-3.0-or-later
*/
import { z } from 'zod'

import { getDrawingStorage } from './drawing-task-state'

const identity = z.string().min(1).max(256)
const digest = z.string().regex(/^[a-f0-9]{64}$/)
const operationSchema = z.object({
  requestId: z.uuid(),
  userId: z.number().int().positive(),
  toolId: identity,
  versionId: identity,
  grantId: identity,
  callId: identity.optional(),
  requestState: digest.optional(),
  confirmationURL: z.string().max(2048).optional(),
  confirmationExpiresAt: z.number().int().nonnegative().optional(),
  maxReservationCredits: z
    .string()
    .regex(/^\d{1,24}$/)
    .optional(),
  mayContinue: z.boolean().optional(),
  maySetAside: z.boolean().optional(),
  prompt: z.string().max(2000),
  model: identity,
  group: identity,
  size: z.string().max(64).optional(),
  quality: z.string().max(64).optional(),
  count: z.number().int().min(1).max(4),
  referenceCount: z.number().int().min(0).max(8),
  createdAt: z.number().int().nonnegative(),
})

export type DrawingOperation = z.infer<typeof operationSchema>

const storageKey = (userId: number) => `lmm_drawing_operation_v1_${userId}`
const recoveryPrefix = (userId: number) => `lmm_drawing_recovery_v1_${userId}_`
const recoveryKey = (userId: number, requestId: string) =>
  `${recoveryPrefix(userId)}${requestId}`

// Save before dispatch. No credentials or uploaded bytes are stored here.
export function saveDrawingOperation(operation: DrawingOperation): void {
  getDrawingStorage().setItem(
    storageKey(operation.userId),
    JSON.stringify(operationSchema.parse(operation))
  )
}

function readSavedOperation(
  userId: number,
  key: string
): DrawingOperation | null {
  try {
    const raw = getDrawingStorage().getItem(key)
    if (!raw) return null
    const result = operationSchema.safeParse(JSON.parse(raw))
    return result.success && result.data.userId === userId ? result.data : null
  } catch {
    return null
  }
}

export function readDrawingOperation(userId: number): DrawingOperation | null {
  return readSavedOperation(userId, storageKey(userId))
}

export function readDrawingRecovery(userId: number, requestId: string) {
  const operation = readSavedOperation(userId, recoveryKey(userId, requestId))
  return operation?.requestId === requestId ? operation : null
}

export function readDrawingRecoveries(userId: number) {
  const store = getDrawingStorage()
  const prefix = recoveryPrefix(userId)
  const operations = []
  for (let index = 0; index < store.length; index += 1) {
    const key = store.key(index)
    if (key?.startsWith(prefix)) {
      const operation = readDrawingRecovery(userId, key.slice(prefix.length))
      if (operation) operations.push(operation)
    }
  }
  return operations.sort((left, right) => right.createdAt - left.createdAt)
}

export function saveDrawingRecovery(operation: DrawingOperation) {
  getDrawingStorage().setItem(
    recoveryKey(operation.userId, operation.requestId),
    JSON.stringify(operationSchema.parse(operation))
  )
}

export function clearDrawingRecovery(userId: number, requestId: string) {
  getDrawingStorage().removeItem(recoveryKey(userId, requestId))
}

export function setDrawingOperationAside(userId: number, requestId: string) {
  const original = readDrawingOperation(userId)
  if (
    original?.requestId !== requestId ||
    !original.maySetAside ||
    original.mayContinue ||
    !original.callId
  ) {
    return false
  }
  // Keep the original address before releasing the active browser slot. A
  // storage error must leave the original slot in place.
  saveDrawingRecovery(original)
  clearDrawingOperation(userId, requestId)
  return true
}

// Only the owner of the same request may clear its local recovery record.
export function clearDrawingOperation(userId: number, requestId: string): void {
  if (readDrawingOperation(userId)?.requestId === requestId) {
    getDrawingStorage().removeItem(storageKey(userId))
  }
}

export const imageCapabilitySchema = z
  .object({
    model: identity,
    group: identity,
    endpoint: z.enum(['generations', 'edits']),
    size: z.string().min(1).max(64),
    quality: z.string().min(1).max(64),
    max_n: z.number().int().min(1).max(4),
    credits_per_image: z.number().int().nonnegative().safe().nullable(),
    reservation_credits_for_one: z
      .number()
      .int()
      .nonnegative()
      .safe()
      .optional(),
    reservation_scope: z.enum(['per_operation', 'per_image']).optional(),
    max_reference_images: z.number().int().min(0).max(8),
    max_reference_bytes: z.number().int().min(0).max(10485760),
    max_total_reference_bytes: z.number().int().min(0).max(16777216),
  })
  .refine(
    (value) =>
      value.credits_per_image !== null ||
      (value.reservation_scope === 'per_operation' &&
        value.reservation_credits_for_one !== undefined),
    'Usage-priced images require an operation reservation'
  )
export type ImageCapability = z.infer<typeof imageCapabilitySchema>
export const imageCapabilitiesSchema = z.object({
  models: z.array(imageCapabilitySchema).max(4096),
})

const generatedImageSchema = z.object({
  url: z.url().optional(),
  b64_json: z
    .string()
    .max(32 * 1024 * 1024)
    .optional(),
  revised_prompt: z.string().max(16384).optional(),
})
export const settledImageSchema = z.object({
  operation_id: identity,
  state: z.literal('completed'),
  charged_credits: z.number().int().nonnegative().safe(),
  billing_pending: z.literal(false),
  output: z.object({ data: z.array(generatedImageSchema).min(1).max(4) }),
})

export function imageConfirmationURL(
  value: unknown,
  origin: string
): string | null {
  const parsed = z
    .object({ confirmation_url: z.string().max(2048) })
    .safeParse(value)
  if (!parsed.success) return null
  try {
    const url = new URL(parsed.data.confirmation_url, origin)
    // Only the Core browser page owns approval; never navigate to provider URLs.
    if (
      url.origin !== origin ||
      !/^\/api\/user\/auth\/images\/confirm\/image:[a-f0-9]{64}$/.test(
        url.pathname
      ) ||
      // URL parsing normalizes dot segments, so also check the supplied path.
      !/^(?:https?:\/\/[^/?#\\\s@]+)?\/api\/user\/auth\/images\/confirm\/image:[a-f0-9]{64}$/.test(
        parsed.data.confirmation_url
      ) ||
      url.username ||
      url.password ||
      url.search ||
      url.hash
    ) {
      return null
    }
    return url.href
  } catch {
    return null
  }
}

export async function referenceImageMetadata(files: readonly File[]) {
  if (
    files.length > 8 ||
    files.reduce((sum, file) => sum + file.size, 0) > 16777216
  ) {
    throw new Error('Invalid reference image limits')
  }
  return Promise.all(
    files.map(async (file) => {
      if (
        !['image/png', 'image/jpeg', 'image/webp'].includes(file.type) ||
        file.size < 1 ||
        file.size > 10485760
      ) {
        throw new Error('Invalid reference image')
      }
      const hash = await crypto.subtle.digest(
        'SHA-256',
        await file.arrayBuffer()
      )
      return {
        media_type: file.type,
        byte_length: file.size,
        sha256: Array.from(new Uint8Array(hash), (byte) =>
          byte.toString(16).padStart(2, '0')
        ).join(''),
      }
    })
  )
}

export function imagePreviewExpiry(value: unknown): number | undefined {
  const result = z
    .object({
      preview: z.object({ expires_at: z.number().int().positive().safe() }),
    })
    .safeParse(value)
  return result.success ? result.data.preview.expires_at : undefined
}
