/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { z } from 'zod'

import { POST_ID } from './model'

const BASE_URL = 'https://lightjunction.github.io/gitforum/'
const id = z.string().regex(POST_ID)
const number = z.number().int().positive()
const count = z.number().int().nonnegative()
const publicEntry = z.object({
  id,
  author: z.string().min(1).max(320),
  created_at: z.iso.datetime(),
})
const comment = publicEntry.extend({ body: z.string().max(65536) })
const summary = publicEntry.extend({
  title: z.string().min(1).max(400),
  likes: count,
  comment_count: count,
})
const list = z.object({
  schema: z.literal(1),
  page: number,
  pages: number,
  posts: z.array(summary).max(20),
})
const detail = summary.extend({
  schema: z.literal(1),
  body: z.string().max(65536),
  comment_pages: number,
  comments: z.array(comment).max(20),
})
const comments = z.object({
  schema: z.literal(1),
  post: id,
  page: number,
  pages: number,
  comments: z.array(comment).max(20),
})

export type ForumSummary = z.infer<typeof summary>
export type ForumDetail = z.infer<typeof detail>
export type ForumBrowseSearch = {
  post?: string
  page?: number
  commentPage?: number
}

function pageNumber(value: unknown) {
  return typeof value === 'number' && Number.isSafeInteger(value) && value > 1
    ? value
    : undefined
}

export function parseForumBrowseSearch(value: Record<string, unknown>): ForumBrowseSearch {
  const post = id.safeParse(value.post)
  return {
    page: pageNumber(value.page),
    post: post.success ? post.data : undefined,
    commentPage: post.success ? pageNumber(value.commentPage) : undefined,
  }
}

async function getJSON<T>(
  path: string,
  schema: z.ZodType<T>,
  signal: AbortSignal,
): Promise<T> {
  const response = await fetch(new URL(path, BASE_URL), {
    credentials: 'omit',
    redirect: 'error',
    referrerPolicy: 'no-referrer',
    signal,
  })
  if (!response.ok) throw new Error(`Forum feed returned HTTP ${response.status}`)
  return schema.parse(await response.json())
}

export async function readForumList(page: number, signal: AbortSignal) {
  const result = await getJSON(page === 1 ? 'index.json' : `page/${page}/index.json`, list, signal)
  if (result.page !== page) throw new Error('Unexpected forum page')
  return result
}

export async function readForumPost(post: string, signal: AbortSignal) {
  const result = await getJSON(`posts/${id.parse(post)}/index.json`, detail, signal)
  if (result.id !== post) throw new Error('Unexpected forum post')
  return result
}

export async function readForumComments(post: string, page: number, signal: AbortSignal) {
  const result = await getJSON(`posts/${id.parse(post)}/comments/${page}.json`, comments, signal)
  if (result.page !== page || result.post !== post) throw new Error('Unexpected comment page')
  return result
}
