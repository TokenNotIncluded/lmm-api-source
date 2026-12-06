/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import i18next from 'i18next'

const reportedErrors = new WeakSet<object>()

function normalizeSaveError(error: unknown): object {
  if (
    (typeof error === 'object' && error !== null) ||
    typeof error === 'function'
  ) {
    return error
  }
  return new Error(
    typeof error === 'string' && error.trim()
      ? error
      : i18next.t('Failed to update setting'),
    { cause: error }
  )
}

/** Keep a rejected save rejected, with an identity shared by its caller and toast. */
export async function runSettingsSave<T>(save: () => Promise<T>): Promise<T> {
  try {
    return await save()
  } catch (error) {
    throw normalizeSaveError(error)
  }
}

export function reportSettingsSaveError(
  error: unknown,
  notify: (error: object) => void
) {
  const normalized = normalizeSaveError(error)
  if (reportedErrors.has(normalized)) return
  notify(normalized)
  reportedErrors.add(normalized)
}

/** React does not observe event-handler promises; only consume a displayed failure. */
export async function settleSettingsEvent(result: void | Promise<unknown>) {
  try {
    await result
  } catch (error) {
    if (
      !(
        (typeof error === 'object' && error !== null) ||
        typeof error === 'function'
      ) ||
      !reportedErrors.has(error)
    ) {
      throw error
    }
  }
}
