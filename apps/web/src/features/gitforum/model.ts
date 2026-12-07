/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
export const MAX_BODY_BYTES = 64 * 1024
export const MAX_TITLE_CHARACTERS = 200
export const POST_ID =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/

export type ForumSearch = {
  action: 'post' | 'comment' | 'like'
  post?: string
  invalid?: boolean
}

export type ForumScope = { userId: number; sessionId: string }

export type ForumSubmission =
  | {
      method: 'post'
      path: '/api/gitforum/posts'
      body: { id: string; title: string; body: string }
    }
  | { method: 'post'; path: string; body: { id: string; body: string } }
  | { method: 'put'; path: string; body: { liked: boolean } }

export type ForumAttempt = {
  submission: ForumSubmission
  uncertain: boolean
} | null

export function failedForumAttempt(
  attempt: ForumAttempt,
  uncertain: boolean,
): ForumAttempt {
  if (!attempt || (!attempt.uncertain && !uncertain)) return null
  return { submission: attempt.submission, uncertain: true }
}

export function parseForumSearch(search: Record<string, unknown>): ForumSearch {
  if (
    search.post === undefined &&
    (search.action === undefined || search.action === 'post')
  ) {
    return { action: 'post' }
  }
  if (
    typeof search.post === 'string' &&
    POST_ID.test(search.post) &&
    (search.action === 'comment' || search.action === 'like')
  ) {
    return { post: search.post, action: search.action }
  }
  return { action: 'post', invalid: true }
}

export function parseForumEmbedAction(
  value: unknown,
  capability: string,
): ForumSearch | undefined {
  if (!value || typeof value !== 'object') return
  const message = value as Record<string, unknown>
  if (
    message.type !== 'gitforum:action' ||
    message.capability !== capability ||
    message.action === undefined
  ) return
  const intent = parseForumSearch({ action: message.action, post: message.post })
  if (!intent.invalid) return intent
}

export function httpsLink(value: unknown): string | undefined {
  if (typeof value !== 'string' || value.length > 4096) return undefined
  try {
    const url = new URL(value)
    if (url.protocol !== 'https:' || url.username || url.password)
      return undefined
    return url.href
  } catch {
    return undefined
  }
}

export function forumPostLink(site: string, post?: string): string | undefined {
  const safe = httpsLink(site)
  if (!safe || (post !== undefined && !POST_ID.test(post))) return undefined
  const base = new URL(safe)
  base.search = ''
  base.hash = ''
  base.pathname = base.pathname.replace(/\/?$/, '/')
  return post ? new URL(`posts/${post}/`, base).href : base.href
}

export function bodyBytes(body: string): number {
  return new TextEncoder().encode(body).byteLength
}

export function createSubmission(
  search: ForumSearch,
  id: string,
  title: string,
  body: string,
  liked: boolean,
): ForumSubmission {
  if (search.invalid || !POST_ID.test(id))
    throw new Error('Invalid forum submission')
  if (search.action === 'like') {
    if (!search.post || !POST_ID.test(search.post))
      throw new Error('Invalid forum post')
    return {
      method: 'put',
      path: `/api/gitforum/posts/${search.post}/like`,
      body: { liked },
    }
  }
  if (!body.trim() || bodyBytes(body) > MAX_BODY_BYTES)
    throw new Error('Invalid forum body')
  if (search.action === 'comment') {
    if (!search.post || !POST_ID.test(search.post))
      throw new Error('Invalid forum post')
    return {
      method: 'post',
      path: `/api/gitforum/posts/${search.post}/comments`,
      body: { id, body },
    }
  }
  if (!title.trim() || [...title].length > MAX_TITLE_CHARACTERS)
    throw new Error('Invalid forum title')
  return {
    method: 'post',
    path: '/api/gitforum/posts',
    body: { id, title, body },
  }
}

export function sameForumScope(
  a: ForumScope,
  b: ForumScope | undefined,
): boolean {
  return a.userId === b?.userId && a.sessionId === b.sessionId
}

export class ForumSessionChanged extends Error {
  constructor() {
    super('Forum session changed')
  }
}

export async function inForumScope<T>(
  scope: ForumScope,
  current: () => ForumScope | undefined,
  action: () => Promise<T>,
): Promise<T> {
  if (!sameForumScope(scope, current())) throw new ForumSessionChanged()
  const result = await action()
  if (!sameForumScope(scope, current())) throw new ForumSessionChanged()
  return result
}
