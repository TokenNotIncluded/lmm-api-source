/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object'
}

/** Repeated HTTP errors update one toast without hiding different failures. */
export function getRequestErrorToastId(error: unknown): string | undefined {
  if (!isRecord(error) || !isRecord(error.response)) return
  const { status, data } = error.response
  if (
    typeof status !== 'number' ||
    !Number.isInteger(status) ||
    status < 400 ||
    status > 599
  ) {
    return
  }

  const nested = isRecord(data) && isRecord(data.error) ? data.error : null
  const message = [
    nested?.message,
    isRecord(data) ? data.message : null,
    error.message,
  ].find((value) => typeof value === 'string' && value.trim())
  if (typeof message !== 'string') return
  const code = isRecord(data)
    ? typeof data.code === 'string'
      ? data.code
      : typeof nested?.code === 'string'
        ? nested.code
        : null
    : null

  // No timer or request cache: Sonner owns the notification's lifetime.
  return JSON.stringify(['request-error', status, code, message])
}
