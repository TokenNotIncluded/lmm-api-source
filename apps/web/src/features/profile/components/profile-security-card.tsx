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
import { ChevronRight, Shield, Trash2 } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { Skeleton } from '@/components/ui/skeleton'
import { useDialogs } from '@/hooks/use-dialog'

import type { UserProfile } from '../types'
import { ChangePasswordDialog } from './dialogs/change-password-dialog'
import { DeleteAccountDialog } from './dialogs/delete-account-dialog'

// ============================================================================
// Profile Security Card Component
// ============================================================================

interface ProfileSecurityCardProps {
  profile: UserProfile | null
  loading: boolean
}

type DialogKey = 'password' | 'delete'

export function ProfileSecurityCard({
  profile,
  loading,
}: ProfileSecurityCardProps) {
  const { t } = useTranslation()
  const dialogs = useDialogs<DialogKey>()

  if (loading) {
    return (
      <div className='bg-card space-y-4 rounded-2xl p-5 sm:p-6'>
        <Skeleton className='h-16 w-full' />
        <Skeleton className='h-16 w-full' />
      </div>
    )
  }

  if (!profile) return null

  const securityActions = [
    {
      icon: Shield,
      title: t('Change Password'),
      description: t('Update your password to keep your account secure'),
      action: () => dialogs.open('password'),
      variant: 'default' as const,
    },
    {
      icon: Trash2,
      title: t('Close account'),
      description: t(
        'Close your account while preserving financial and audit records.'
      ),
      action: () => dialogs.open('delete'),
      variant: 'destructive' as const,
    },
  ]

  return (
    <>
      <section
        aria-label={t('Security')}
        className='bg-card grid gap-1 rounded-2xl p-2 sm:p-3 @min-[44rem]/profile:grid-cols-2'
      >
        {securityActions.map((item) => (
          <button
            key={item.title}
            type='button'
            onClick={item.action}
            className='hover:bg-muted focus-visible:outline-ring flex w-full items-center gap-3 rounded-xl p-3 text-start transition-colors focus-visible:outline-2'
          >
            <item.icon
              className='text-muted-foreground size-4 shrink-0'
              aria-hidden='true'
            />
            <span className='min-w-0 flex-1 space-y-1'>
              <span
                className={
                  item.variant === 'destructive'
                    ? 'text-destructive block text-sm font-medium'
                    : 'block text-sm font-medium'
                }
              >
                {item.title}
              </span>
              <span className='text-muted-foreground block text-xs leading-relaxed sm:text-sm'>
                {item.description}
              </span>
            </span>
            <ChevronRight
              className='text-muted-foreground size-4 shrink-0 rtl:rotate-180'
              aria-hidden='true'
            />
          </button>
        ))}
      </section>

      {/* Dialogs */}
      <ChangePasswordDialog
        open={dialogs.isOpen('password')}
        onOpenChange={(open) =>
          open ? dialogs.open('password') : dialogs.close('password')
        }
        username={profile.username}
      />

      <DeleteAccountDialog
        open={dialogs.isOpen('delete')}
        onOpenChange={(open) =>
          open ? dialogs.open('delete') : dialogs.close('delete')
        }
        username={profile.username}
      />
    </>
  )
}
