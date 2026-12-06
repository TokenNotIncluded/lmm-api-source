/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  reportSettingsSaveError,
  runSettingsSave,
  settleSettingsEvent,
} from './settings-save-errors'

test('a displayed save failure remains rejected for its direct caller and notifies once', async () => {
  const failure = new Error('Save rejected')
  let notifications = 0
  const result = runSettingsSave(async () => {
    throw failure
  }).catch((error: unknown) => {
    reportSettingsSaveError(error, () => notifications++)
    throw error
  })

  await settleSettingsEvent(result)
  await assert.rejects(result, (error) => error === failure)
  reportSettingsSaveError(failure, () => notifications++)
  assert.equal(notifications, 1)
})

test('non-object save rejections share their normalized identity with the DOM boundary', async () => {
  for (const cause of ['Server refused the update', 503, null, undefined]) {
    let normalized: unknown
    const result = runSettingsSave(async () => {
      throw cause
    }).catch((error: unknown) => {
      normalized = error
      reportSettingsSaveError(error, () => {})
      throw error
    })

    await settleSettingsEvent(result)
    assert.ok(normalized instanceof Error)
    assert.equal(normalized.cause, cause)
    if (typeof cause === 'string') assert.equal(normalized.message, cause)
    await assert.rejects(result, (error) => error === normalized)
  }
})

test('DOM events preserve failures that have not been reported', async () => {
  for (const failure of [
    new Error('Unexpected render failure'),
    'raw rejection',
    null,
  ]) {
    await assert.rejects(
      settleSettingsEvent(Promise.reject(failure)),
      (error) => error === failure
    )
  }
})

test('a failed notification does not mark the save error as displayed', async () => {
  const failure = new Error('Save rejected')
  const notificationFailure = new Error('Notification failed')
  assert.throws(
    () =>
      reportSettingsSaveError(failure, () => {
        throw notificationFailure
      }),
    (error) => error === notificationFailure
  )
  await assert.rejects(
    settleSettingsEvent(Promise.reject(failure)),
    (error) => error === failure
  )
})
