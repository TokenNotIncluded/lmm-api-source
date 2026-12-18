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
import {
  LaptopIcon,
  SmartPhone01Icon,
  ArrowDown01Icon,
} from '@hugeicons/core-free-icons'
import { HugeiconsIcon } from '@hugeicons/react'
import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import dayjs from '@/lib/dayjs'
import { formatTimestampRelative } from '@/lib/format'
import type { LoginSession } from '@/stores/auth-store'

import { loginSessionExpiresAt } from './login-session-expiry'
import { loginMethodLabel, loginSessionDevice } from './login-session-utils'

interface LoginSessionItemProps {
  session: LoginSession
  sessionAutoLogout?: boolean
  disabled?: boolean
  onRevoke: (session: LoginSession) => void
}

export function LoginSessionItem({
  session,
  sessionAutoLogout = true,
  disabled = false,
  onRevoke,
}: LoginSessionItemProps) {
  const { t, i18n } = useTranslation()
  const descriptionId = useId()
  const device = loginSessionDevice(session, t)
  const mobile =
    /iPhone|iPad|Android|Mobile/.test(session.user_agent ?? '') ||
    device.endsWith(' · iOS')
  const lastActive = dayjs.unix(session.last_active_at)

  return (
    <div className='@container/session'>
      <div className='grid grid-cols-[auto_minmax(0,1fr)] items-start gap-x-3 gap-y-1 py-4 @min-[28rem]/session:grid-cols-[auto_minmax(0,1fr)_auto]'>
        <div
          className={
            session.current
              ? 'bg-primary/10 text-primary flex size-10 items-center justify-center rounded-xl'
              : 'bg-muted text-muted-foreground flex size-10 items-center justify-center rounded-xl'
          }
        >
          <HugeiconsIcon
            icon={mobile ? SmartPhone01Icon : LaptopIcon}
            className='size-5'
            strokeWidth={1.8}
            aria-hidden='true'
          />
        </div>
        <div className='min-w-0 wrap-anywhere'>
          <div className='flex flex-wrap items-center gap-x-2 gap-y-1'>
            <p className='font-medium'>{device}</p>
            {session.current && <Badge variant='success'>{t('Current')}</Badge>}
          </div>
          <p
            id={descriptionId}
            className='text-muted-foreground mt-1 text-sm tabular-nums'
          >
            {t('IP: {{ip}} · Method: {{method}}', {
              ip: session.ip || t('Unknown'),
              method: loginMethodLabel(session.login_method, t),
            })}
          </p>
          <p
            className='text-muted-foreground mt-1 text-sm tabular-nums'
            title={lastActive.format('YYYY-MM-DD HH:mm:ss')}
          >
            {t('Last active {{time}} · Expires {{expires}}', {
              time: formatTimestampRelative(
                session.last_active_at,
                'seconds',
                i18n.resolvedLanguage || i18n.language
              ),
              expires: dayjs
                .unix(loginSessionExpiresAt(session, sessionAutoLogout))
                .format('YYYY-MM-DD HH:mm'),
            })}
          </p>
          <details className='group/meta mt-1'>
            <summary className='text-muted-foreground hover:text-foreground flex min-h-11 w-fit cursor-pointer items-center gap-1 rounded-md text-sm focus-visible:outline-2 focus-visible:outline-offset-2 @min-[28rem]/session:min-h-8'>
              {t('Details')}
              <HugeiconsIcon
                icon={ArrowDown01Icon}
                aria-hidden='true'
                className='size-3.5 transition-transform group-open/meta:rotate-180 motion-reduce:transition-none'
              />
            </summary>
            <dl className='motion-safe:animate-in motion-safe:fade-in motion-safe:slide-in-from-top-1 grid gap-2 pb-2 text-sm duration-150'>
              <div>
                <dt className='text-muted-foreground text-xs'>
                  {t('Created at')}
                </dt>
                <dd className='tabular-nums'>
                  {dayjs.unix(session.created_at).format('YYYY-MM-DD HH:mm:ss')}
                </dd>
              </div>
              {session.user_agent && (
                <div>
                  <dt className='text-muted-foreground text-xs'>
                    {t('User Agent')}
                  </dt>
                  <dd
                    className='mt-1 font-mono text-xs leading-relaxed'
                    dir='ltr'
                  >
                    {session.user_agent}
                  </dd>
                </div>
              )}
            </dl>
          </details>
        </div>
        <Button
          type='button'
          variant={session.current ? 'outline' : 'ghost'}
          size='sm'
          aria-describedby={descriptionId}
          disabled={disabled}
          className='col-span-2 h-auto min-h-11 max-w-full whitespace-normal @min-[28rem]/session:col-span-1'
          onClick={() => onRevoke(session)}
        >
          {session.current ? t('Sign out') : t('Revoke')}
        </Button>
      </div>
    </div>
  )
}
