/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import type { NativeGenerationOperation } from '../native-api'

/** Use the operation descriptors returned by Core. A model path is a template. */
export function nativeGenerationPreview(
  input: string,
  operations: readonly NativeGenerationOperation[]
) {
  let url: URL
  try {
    if (!input.startsWith('https://') || /[\s@#\\]/u.test(input)) return null
    url = new URL(input)
  } catch {
    return null
  }

  const pathname = url.pathname.replace(/\/+$/, '')
  for (const operation of operations) {
    const path = `/${operation.segments.join('/')}`
    const search = operation.query ? `?${operation.query}` : ''
    if (url.search && url.search !== search) continue
    if (operation.model_action) {
      const separator = pathname.lastIndexOf('/')
      if (
        pathname.slice(0, separator).endsWith(path) &&
        pathname.slice(separator + 1).endsWith(`:${operation.model_action}`)
      ) {
        return {
          suggestedBase:
            url.origin + pathname.slice(0, separator - path.length),
          urls: [],
        }
      }
    } else if (pathname.endsWith(path)) {
      return {
        suggestedBase: url.origin + pathname.slice(0, -path.length),
        urls: [],
      }
    }
  }
  if (input.includes('?')) return null

  return {
    suggestedBase: null,
    urls: operations.map((operation) => ({
      stream: operation.stream,
      url:
        `${url.origin}${pathname}/${operation.segments.join('/')}` +
        (operation.model_action ? `/{model}:${operation.model_action}` : '') +
        (operation.query ? `?${operation.query}` : ''),
    })),
  }
}
