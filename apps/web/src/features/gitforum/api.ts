/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { isAxiosError } from 'axios'
import { z } from 'zod'

import { api, type ApiRequestConfig } from '@/lib/api'
import { useAuthStore } from '@/stores/auth-store'

import {
  httpsLink,
  inForumScope,
  POST_ID,
  POST_STATUSES,
  type ModerationRequest,
  type ForumScope,
  type ForumSubmission,
} from './model'

const https = z.string().refine((value) => !!httpsLink(value))
const blobSha = z.string().regex(/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/)
const contextSchema = z.object({
  can_moderate: z.boolean().default(false),
  site_url: https,
  repository_url: https,
  author: z.object({
    id: z.string().regex(/^[0-9a-f]{64}$/),
    name: z.string().min(1).max(320),
  }),
  post: z
    .object({
      id: z.string().regex(POST_ID),
      title: z.string(),
      status: z.enum(POST_STATUSES).optional(),
      duplicate_of: z.string().regex(POST_ID).optional(),
      version: blobSha.optional(),
    })
    .optional(),
  liked: z.boolean().optional(),
})
const receiptSchema = z.object({
  path: z.string().min(1),
  content_url: https,
  commit_url: https.optional(),
  commit_sha: z
    .string()
    .regex(/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/)
    .optional(),
  blob_sha: blobSha,
  replayed: z.boolean(),
  published: z.literal(false),
})

export type ForumContext = z.infer<typeof contextSchema> & {
  locallyModerated?: true
}
export type ForumReceipt = z.infer<typeof receiptSchema>

export function currentForumScope(): ForumScope | undefined {
  const { user, session, accessToken } = useAuthStore.getState().auth
  if (!user || !session?.sid || !accessToken) return undefined
  return { userId: user.id, sessionId: session.sid }
}

function options(scope: ForumScope, signal: AbortSignal): ApiRequestConfig {
  return {
    authScope: scope,
    signal,
    timeout: 25000,
    disableDuplicate: true,
    skipBusinessError: true,
    skipErrorHandler: true,
  }
}

export async function loadForumContext(
  scope: ForumScope,
  signal: AbortSignal,
  post?: string
): Promise<ForumContext> {
  return inForumScope(scope, currentForumScope, async () => {
    const response = await api.get<unknown>('/api/gitforum/context', {
      ...options(scope, signal),
      params: post ? { post } : undefined,
    })
    const { data } = z
      .object({ success: z.literal(true), data: contextSchema })
      .parse(response.data)
    if (post && data.post?.id !== post) {
      throw new Error('Invalid forum post context')
    }
    return data
  })
}

export async function submitForum(
  scope: ForumScope,
  signal: AbortSignal,
  submission: ForumSubmission | ModerationRequest
): Promise<ForumReceipt> {
  return inForumScope(scope, currentForumScope, async () => {
    const response = await api.request<unknown>({
      ...options(scope, signal),
      method: submission.method,
      url: submission.path,
      data: submission.body,
    })
    return z
      .object({ success: z.literal(true), data: receiptSchema })
      .parse(response.data).data
  })
}

export function forumFailure(error: unknown): {
  message: string
  uncertain: boolean
  retryAfter: number
} {
  const response = isAxiosError(error) ? error.response : undefined
  const status = response?.status
  const retry = Number(
    response?.data?.error?.retry_after ?? response?.headers?.['retry-after']
  )
  const retryAfter =
    Number.isFinite(retry) && retry > 0 ? Math.min(Math.ceil(retry), 86400) : 0
  if (status === 401 || status === 403) {
    return {
      message: 'Sign in again to continue.',
      uncertain: false,
      retryAfter: 0,
    }
  }
  if (status === 404) {
    return {
      message: 'Unable to load the forum.',
      uncertain: false,
      retryAfter: 0,
    }
  }
  if (status === 409) {
    return {
      message:
        'This submission conflicts with an existing record. Your draft has been kept.',
      uncertain: false,
      retryAfter: 0,
    }
  }
  if (status === 429) {
    return {
      message: 'Please wait before submitting again.',
      uncertain: false,
      retryAfter,
    }
  }
  if (status === 400 || status === 422) {
    return {
      message:
        'The submission was rejected. Check the title and text before retrying.',
      uncertain: false,
      retryAfter: 0,
    }
  }
  return {
    message: 'The result is uncertain. Retry the same submission to check it.',
    uncertain: true,
    retryAfter,
  }
}
