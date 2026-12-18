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
import { useTranslation } from 'react-i18next'

import { ConfirmDialog } from '@/components/confirm-dialog'
import dayjs from '@/lib/dayjs'
import type { LoginSession } from '@/stores/auth-store'

import { loginMethodLabel, loginSessionDevice } from './login-session-utils'

interface LoginSessionDialogsProps {
  revokeTarget: LoginSession | null
  confirmOthers: boolean
  revoking: boolean
  revokingOthers: boolean
  onRevokeTargetChange: (session: LoginSession | null) => void
  onConfirmOthersChange: (open: boolean) => void
  onRevoke: () => void
  onRevokeOthers: () => void
}

export function LoginSessionDialogs({
  revokeTarget,
  confirmOthers,
  revoking,
  revokingOthers,
  onRevokeTargetChange,
  onConfirmOthersChange,
  onRevoke,
  onRevokeOthers,
}: LoginSessionDialogsProps) {
  const { t } = useTranslation()

  return (
    <>
      <ConfirmDialog
        open={Boolean(revokeTarget)}
        onOpenChange={(open) => !open && onRevokeTargetChange(null)}
        title={
          revokeTarget?.current
            ? t('Sign out this device?')
            : t('Revoke session?')
        }
        desc={
          <>
            {revokeTarget && (
              <div className='bg-muted mb-3 space-y-1 rounded-xl p-3 wrap-anywhere tabular-nums'>
                <p className='text-foreground font-medium'>
                  {loginSessionDevice(revokeTarget, t)}
                </p>
                <p>
                  {t('IP: {{ip}} · Method: {{method}}', {
                    ip: revokeTarget.ip || t('Unknown'),
                    method: loginMethodLabel(revokeTarget.login_method, t),
                  })}
                </p>
                <p>
                  {t('Created at')} ·{' '}
                  {dayjs
                    .unix(revokeTarget.created_at)
                    .format('YYYY-MM-DD HH:mm:ss')}
                </p>
              </div>
            )}
            {t(
              'This session will lose access immediately and must sign in again.'
            )}
          </>
        }
        confirmText={revokeTarget?.current ? t('Sign out') : t('Revoke')}
        destructive
        isLoading={revoking}
        handleConfirm={onRevoke}
      />

      <ConfirmDialog
        open={confirmOthers}
        onOpenChange={onConfirmOthersChange}
        title={t('Sign out other sessions?')}
        desc={t(
          'Every other device will lose access immediately. This device will remain signed in.'
        )}
        confirmText={t('Sign out others')}
        destructive
        isLoading={revokingOthers}
        handleConfirm={onRevokeOthers}
      />
    </>
  )
}
