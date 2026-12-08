/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { useAuthStore } from '@/stores/auth-store'

import { registerProfileAgeTranslations } from './age-i18n'

export function ProfileAgePublicKey({
  ownerId,
  publicKey,
}: {
  ownerId: number
  publicKey: string
}) {
  const { t, i18n } = useTranslation()
  registerProfileAgeTranslations(i18n)
  const [notice, setNotice] = useState<'copied' | 'failed' | null>(null)
  const currentUserId = useAuthStore((state) => state.auth.user?.id)
  if (ownerId !== currentUserId || !publicKey) return null

  async function copy() {
    if (useAuthStore.getState().auth.user?.id !== ownerId) return
    try {
      await navigator.clipboard.writeText(publicKey)
      if (useAuthStore.getState().auth.user?.id === ownerId) {
        setNotice('copied')
      }
    } catch {
      if (useAuthStore.getState().auth.user?.id === ownerId) {
        setNotice('failed')
      }
    }
  }

  return (
    <div className='mt-7 max-w-3xl space-y-3 border-t pt-6'>
      <Label htmlFor='profile-age-public-key'>{t('age public key')}</Label>
      <p id='profile-age-help' className='text-muted-foreground text-sm'>
        {t(
          'Share this key to receive encrypted content. The platform manages your private key.'
        )}
      </p>
      <div className='flex min-w-0 flex-col gap-3 sm:flex-row sm:items-center'>
        <Textarea
          id='profile-age-public-key'
          value={publicKey}
          readOnly
          rows={2}
          aria-describedby='profile-age-help'
          className='min-w-0 flex-1 break-all font-mono text-sm leading-relaxed'
          onFocus={(event) => event.currentTarget.select()}
        />
        <Button type='button' variant='outline' onClick={() => void copy()}>
          {t('Copy public key')}
        </Button>
      </div>
      {notice && (
        <p
          role={notice === 'copied' ? 'status' : 'alert'}
          className={notice === 'copied' ? 'text-success text-sm' : 'text-destructive text-sm'}
        >
          {notice === 'copied'
            ? t('Public key copied')
            : t('Copy failed. Select the public key and copy it manually.')}
        </p>
      )}
    </div>
  )
}
