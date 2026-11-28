/*
Copyright (C) 2023-2026 QuantumNous

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program. If not, see <https://www.gnu.org/licenses/>.

For commercial licensing, please contact support@quantumnous.com
*/
import assert from 'node:assert/strict'
import { describe, test } from 'node:test'

import i18next from 'i18next'

import {
  getServerErrorMessage,
  getSafeOAuthAccessDeniedMessage,
  getServerErrorMessageKey,
  getServerErrorToastId,
} from './server-error-message'

describe('server error message mapping', () => {
  test('reads Core and legacy failure reasons before a transport status', () => {
    assert.equal(
      getServerErrorMessage({
        message: 'Request failed with status code 503',
        response: {
          data: {
            error: {
              code: 'core_migration_incomplete',
              message: 'Performance history is unavailable',
            },
          },
        },
      }),
      'Performance history is unavailable'
    )
    assert.equal(
      getServerErrorMessage({ success: false, message: 'legacy reason' }),
      'legacy reason'
    )
    assert.equal(
      getServerErrorMessage(new Error('network failure')),
      'network failure'
    )
    assert.equal(getServerErrorMessage({ success: false }), null)
  })

  test('distinguishes catalog probe failures from storage and draft conflicts', async () => {
    await i18next.init({ lng: 'en', resources: { en: { translation: {} } } })
    assert.equal(
      getServerErrorMessage({
        response: {
          status: 502,
          data: {
            code: 'CHANNEL_CATALOG_UPSTREAM_ERROR',
            data: { upstream_status: 403 },
          },
        },
      }),
      'The upstream model catalog request failed (HTTP 403).'
    )
    assert.equal(
      getServerErrorMessage({
        code: 'CHANNEL_CATALOG_UPSTREAM_ERROR',
        data: { upstream_status: 'invalid' },
      }),
      'Failed to fetch models'
    )
    assert.equal(
      getServerErrorMessage({ code: 'CHANNEL_CATALOG_TIMEOUT' }),
      'The upstream model catalog request timed out.'
    )
    assert.equal(
      getServerErrorMessage({ code: 'CHANNEL_CATALOG_UNAVAILABLE' }),
      'The upstream model catalog is unavailable.'
    )
    assert.equal(
      getServerErrorMessage({
        code: 'CHANNEL_CONTROL_UNAVAILABLE',
        message: 'Channel configuration storage is unavailable',
      }),
      'Channel configuration storage is unavailable'
    )
    assert.equal(
      getServerErrorMessage({
        code: 'CHANNEL_VERSION_CONFLICT',
        message: 'Configuration changed; reload before saving',
      }),
      'Configuration changed; reload before saving'
    )
  })

  test('maps nested edge outage responses without claiming a save failed', () => {
    const error = {
      response: {
        status: 503,
        data: {
          error: {
            code: 'service_temporarily_unavailable',
            message: 'raw edge diagnostic',
          },
        },
      },
    }
    assert.equal(
      getServerErrorMessageKey(error),
      'The service is temporarily unavailable. Please try again later.'
    )
    assert.equal(
      getServerErrorToastId(error),
      'service-temporarily-unavailable'
    )
    assert.equal(
      getServerErrorToastId({
        response: { status: 503, data: { code: 'OTHER' } },
      }),
      undefined
    )
    assert.equal(getServerErrorMessageKey({ error: { code: 'OTHER' } }), null)
    assert.equal(getServerErrorMessageKey({ error: 'invalid' }), null)
  })

  test('maps a declined GitHub migration to a safe recovery path', () => {
    assert.equal(
      getServerErrorMessageKey({
        code: 'oauth.github_migration_declined',
        message: 'raw server detail',
      }),
      'GitHub account ownership could not be verified. Sign in another way and relink GitHub in account settings.'
    )
  })

  test('maps the active-session limit to recovery instructions', () => {
    const message = getServerErrorMessageKey({ code: 'AUTH_SESSION_LIMIT' })

    assert.match(message ?? '', /Sign out other sessions/)
    assert.match(message ?? '', /reset your password/)
  })

  test('maps an Axios-shaped issuance limit to rolling-window guidance', () => {
    const message = getServerErrorMessageKey({
      response: { data: { code: 'AUTH_SESSION_ISSUANCE_LIMIT' } },
    })

    assert.match(message ?? '', /rolling window/)
    assert.equal(getServerErrorMessageKey({ code: 'UNKNOWN_CODE' }), null)
  })

  test('maps stable Telegram bind errors without exposing server text', () => {
    const expected = {
      TELEGRAM_BIND_DISABLED: 'Telegram binding is disabled.',
      TELEGRAM_BIND_INVALID_REQUEST:
        'The Telegram authorization request is invalid or expired.',
      TELEGRAM_BIND_FLOW_INVALID:
        'This Telegram binding request has expired or has already been used.',
      TELEGRAM_BIND_SESSION_INVALID:
        'The login session that started this Telegram binding is no longer valid.',
      TELEGRAM_BIND_ALREADY_BOUND: 'This Telegram account is already bound.',
      TELEGRAM_BIND_USER_DELETED: 'This user account no longer exists.',
      TELEGRAM_BIND_USER_DISABLED: 'This user account is disabled.',
      TELEGRAM_BIND_INTERNAL_ERROR:
        'Telegram binding failed. Please try again.',
    }

    for (const [code, message] of Object.entries(expected)) {
      assert.equal(getServerErrorMessageKey({ code }), message)
    }

    assert.equal(
      getServerErrorMessageKey({
        response: {
          data: { code: 'TELEGRAM_BIND_INTERNAL_ERROR', message: 'raw detail' },
        },
      }),
      expected.TELEGRAM_BIND_INTERNAL_ERROR
    )
  })

  test('maps subscription payment configuration failures to operator guidance', () => {
    assert.equal(
      getServerErrorMessageKey({
        code: 'SUBSCRIPTION_PLAN_PAYMENT_METHOD_REQUIRED',
      }),
      'Configure at least one available payment method before enabling this plan.'
    )
  })
})

test('OAuth denial and legal-acceptance codes use existing localized keys', () => {
  assert.equal(
    getServerErrorMessageKey({ code: 'OAUTH_ACCESS_DENIED' }),
    'OAuth failed'
  )
  assert.equal(
    getServerErrorMessageKey({
      error: { code: 'AUTH_LEGAL_ACCEPTANCE_REQUIRED' },
    }),
    'Please agree to the legal terms first'
  )
})
test('only an explicit server OAuth denial exposes short plain text, never generic exceptions or HTML', () => {
  const denial = {
    success: false,
    code: 'OAUTH_ACCESS_DENIED',
    message: 'Ask your workspace owner to enable this sign-in.',
  }
  assert.equal(getSafeOAuthAccessDeniedMessage(denial), denial.message)
  assert.equal(
    getSafeOAuthAccessDeniedMessage({
      response: {
        data: { error: { code: denial.code, message: denial.message } },
      },
    }),
    denial.message
  )
  for (const message of [
    '<script>secret()</script>',
    'unsafe\nstack',
    'x'.repeat(501),
    '',
  ]) {
    assert.equal(getSafeOAuthAccessDeniedMessage({ ...denial, message }), null)
  }
  assert.equal(
    getSafeOAuthAccessDeniedMessage(
      Object.assign(new Error('internal file secret'), { code: denial.code })
    ),
    null
  )
  assert.equal(
    getSafeOAuthAccessDeniedMessage({ ...denial, code: 'SOME_INTERNAL_ERROR' }),
    null
  )
})
