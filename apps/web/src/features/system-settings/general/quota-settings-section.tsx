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
import { Link } from '@tanstack/react-router'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { readNativeUsersScope } from '@/features/native-users/access'
import { ROLE } from '@/lib/roles'
import { useAuthStore } from '@/stores/auth-store'

import {
  BILLING_SECTION_IDS,
  getBillingSectionMeta,
} from '../billing/section-registry'
import { SettingsSection } from '../components/settings-section'

export function QuotaSettingsSection() {
  const { t } = useTranslation()
  const scope = readNativeUsersScope(useAuthStore((state) => state.auth))
  return (
    <SettingsSection title={t('Quota Settings')}>
      <div className='max-w-3xl space-y-8'>
        {scope?.role === ROLE.SUPER_ADMIN && (
          <Button
            render={
              <Link
                to='/system-settings/billing/$section'
                params={{ section: 'payment' }}
                hash='wallet'
              />
            }
            variant='outline'
          >
            {t('Wallet top-up presets')}
          </Button>
        )}
        <div className='divide-y'>
          {BILLING_SECTION_IDS.filter((section) => section !== 'quota').map(
            (section) => (
              <div
                key={section}
                className='flex items-center justify-between gap-4 py-4'
              >
                <h3 className='font-medium'>
                  {t(getBillingSectionMeta(section).titleKey)}
                </h3>
                <Button
                  render={
                    <Link
                      to='/system-settings/billing/$section'
                      params={{ section }}
                    />
                  }
                  variant='outline'
                  className='shrink-0'
                >
                  {t('Open')}
                </Button>
              </div>
            )
          )}
        </div>
      </div>
    </SettingsSection>
  )
}
