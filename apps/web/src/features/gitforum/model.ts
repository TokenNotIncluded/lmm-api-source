/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
export const MAX_BODY_BYTES = 64 * 1024
export const MAX_TITLE_CHARACTERS = 200
export const POST_ID =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/

export const POST_STATUSES = [
  'open',
  'completed',
  'duplicate',
  'closed',
] as const
export type PostStatus = (typeof POST_STATUSES)[number]
export type ModerationAction = PostStatus | 'delete'
export type ModerationRequest =
  | {
      method: 'put'
      path: string
      body: { status: PostStatus; version: string; duplicate_of?: string }
    }
  | { method: 'delete'; path: string; body: { version: string } }

export function originalPostId(input: string, post: string, origin: string) {
  let id = input.trim()
  if (!POST_ID.test(id)) {
    try {
      const url = new URL(id, origin)
      const values = url.searchParams.getAll('post')
      if (
        url.origin !== origin ||
        url.username ||
        url.password ||
        url.pathname !== '/forum' ||
        values.length !== 1
      ) {
        return undefined
      }
      id = values[0]
    } catch {
      return undefined
    }
  }
  return POST_ID.test(id) && id !== post ? id : undefined
}

export function moderationRequest(
  post: string,
  version: string,
  action: ModerationAction,
  original?: string
): ModerationRequest {
  if (!POST_ID.test(post) || !/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(version)) {
    throw new Error('Invalid post revision')
  }
  const path = `/api/gitforum/posts/${post}`
  if (action === 'delete') return { method: 'delete', path, body: { version } }
  const body = { status: action, version }
  if (action === 'duplicate' && original) {
    if (original === post || !POST_ID.test(original)) {
      throw new Error('Invalid original post')
    }
    return {
      method: 'put',
      path: `${path}/status`,
      body: { ...body, duplicate_of: original },
    }
  }
  return { method: 'put', path: `${path}/status`, body }
}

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
  uncertain: boolean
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

export function httpsLink(value: unknown): string | undefined {
  if (typeof value !== 'string' || value.length > 4096) return undefined
  try {
    const url = new URL(value)
    if (url.protocol !== 'https:' || url.username || url.password) {
      return undefined
    }
    return url.href
  } catch {
    return undefined
  }
}

export function bodyBytes(body: string): number {
  return new TextEncoder().encode(body).byteLength
}

export function createSubmission(
  search: ForumSearch,
  id: string,
  title: string,
  body: string,
  liked: boolean
): ForumSubmission {
  if (search.invalid || !POST_ID.test(id)) {
    throw new Error('Invalid forum submission')
  }
  if (search.action === 'like') {
    if (!search.post || !POST_ID.test(search.post)) {
      throw new Error('Invalid forum post')
    }
    return {
      method: 'put',
      path: `/api/gitforum/posts/${search.post}/like`,
      body: { liked },
    }
  }
  if (!body.trim() || bodyBytes(body) > MAX_BODY_BYTES) {
    throw new Error('Invalid forum body')
  }
  if (search.action === 'comment') {
    if (!search.post || !POST_ID.test(search.post)) {
      throw new Error('Invalid forum post')
    }
    return {
      method: 'post',
      path: `/api/gitforum/posts/${search.post}/comments`,
      body: { id, body },
    }
  }
  if (!title.trim() || [...title].length > MAX_TITLE_CHARACTERS) {
    throw new Error('Invalid forum title')
  }
  return {
    method: 'post',
    path: '/api/gitforum/posts',
    body: { id, title, body },
  }
}

export function sameForumScope(
  a: ForumScope,
  b: ForumScope | undefined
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
  action: () => Promise<T>
): Promise<T> {
  if (!sameForumScope(scope, current())) throw new ForumSessionChanged()
  const result = await action()
  if (!sameForumScope(scope, current())) throw new ForumSessionChanged()
  return result
}

// Recover the mobile keyboard's middle-dot typo only in an unfinished code
// fence followed by a new section. Keep valid fences and stored posts intact.
export function repairForumCodeFence(body: string): string {
  const lines = body.split(/(\r\n|\n|\r)/)
  let open: string | undefined
  let repairable = false
  let candidate = -1
  let ambiguous = false
  for (let i = 0; i < lines.length; i += 2) {
    const line = lines[i]
    const fence = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line)
    if (!open) {
      if (!fence || (fence[1][0] === '`' && fence[2].includes('`'))) continue
      open = fence[1]
      repairable = open === '```' && /^\s*[\w.+#-]+\s*$/.test(fence[2])
      candidate = -1
      ambiguous = false
      continue
    }
    if (
      fence &&
      fence[1][0] === open[0] &&
      fence[1].length >= open.length &&
      !fence[2].trim()
    ) {
      open = undefined
      continue
    }
    if (
      repairable &&
      /^ {0,3}···[ \t]*$/.test(line) &&
      lines[i + 2]?.trim() === '' &&
      /^ {0,3}#{1,6}[ \t]+\S/.test(lines[i + 4] ?? '')
    ) {
      ambiguous ||= candidate >= 0
      candidate = i
    }
  }
  if (!open || candidate < 0 || ambiguous) return body
  lines[candidate] = lines[candidate].replace('···', '```')
  return lines.join('')
}
