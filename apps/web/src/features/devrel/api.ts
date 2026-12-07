/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */

import {
  DEVREL_PAGE_SIZE,
  devRelFilters,
  type DevRelDirectoryResponse,
  type DevRelPageCursor,
  type DevRelSearch,
  type DevRelUserResponse,
} from './model'

export class DevRelApiError extends Error {
  constructor(
    message: string,
    public readonly status: number,
    public readonly code: string,
  ) {
    super(message)
    this.name = 'DevRelApiError'
  }
}

function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function profile(value: unknown): boolean {
  if (!record(value) || !record(value.github) || !record(value.meta)) return false
  return Number.isSafeInteger(value.github.id) && Number(value.github.id) > 0
    && typeof value.github.login === 'string'
    && ['pending', 'ready', 'unavailable'].includes(String(value.meta.status))
}

async function request(url: string, signal?: AbortSignal, fetcher: typeof fetch = fetch): Promise<unknown> {
  const response = await fetcher(url, {
    method: 'GET',
    headers: { Accept: 'application/json' },
    credentials: 'same-origin',
    signal,
  })
  let body: unknown
  try {
    body = await response.json()
  } catch (error) {
    if (signal?.aborted || (error instanceof Error && error.name === 'AbortError')) throw error
    body = null
  }
  if (!response.ok) {
    const error = record(body) && record(body.error) ? body.error : undefined
    throw new DevRelApiError(
      typeof error?.message === 'string' ? error.message : `HTTP ${response.status}`,
      response.status,
      typeof error?.code === 'string' ? error.code : 'devrel_request_failed',
    )
  }
  return body
}

export function isDevRelSnapshotChanged(error: unknown): boolean {
  return error instanceof DevRelApiError && error.status === 409 && error.code === 'devrel_snapshot_changed'
}

export function retryDevRelQuery(failureCount: number, error: unknown): boolean {
  if (failureCount >= 1 || isDevRelSnapshotChanged(error)) return false
  return !(error instanceof DevRelApiError) || error.status >= 500
}

export function devRelSearchUrl(search: DevRelSearch, page: DevRelPageCursor = {}): string {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(devRelFilters(search))) {
    params.set(key, String(value))
  }
  params.set('limit', String(DEVREL_PAGE_SIZE))
  if (page.after !== undefined) params.set('after', String(page.after))
  if (page.generation !== undefined) params.set('generation', page.generation)
  return `/api/devrel/search?${params.toString()}`
}

export async function fetchDevRelDirectory(
  search: DevRelSearch,
  page: DevRelPageCursor = {},
  signal?: AbortSignal,
  fetcher: typeof fetch = fetch,
): Promise<DevRelDirectoryResponse> {
  const body = await request(devRelSearchUrl(search, page), signal, fetcher)
  if (!record(body) || body.schema !== 1 || typeof body.generation !== 'string'
    || !Array.isArray(body.users) || !body.users.every(profile) || !record(body.counts) || !record(body.sync)
    || typeof body.has_more !== 'boolean' || typeof body.partial !== 'boolean'
    || (body.has_more && (!Number.isSafeInteger(body.next_after) || Number(body.next_after) <= (page.after ?? 0)))) {
    throw new DevRelApiError('Invalid directory response', 502, 'devrel_invalid_response')
  }
  return body as unknown as DevRelDirectoryResponse
}

export async function fetchDevRelUser(
  id: number,
  signal?: AbortSignal,
  fetcher: typeof fetch = fetch,
): Promise<DevRelUserResponse> {
  const body = await request(`/api/devrel/users/${id}`, signal, fetcher)
  if (!record(body) || body.schema !== 1 || typeof body.generation !== 'string'
    || !profile(body.user) || !record(body.user) || !record(body.user.github)
    || body.user.github.id !== id) {
    throw new DevRelApiError('Invalid profile response', 502, 'devrel_invalid_response')
  }
  return body as unknown as DevRelUserResponse
}

