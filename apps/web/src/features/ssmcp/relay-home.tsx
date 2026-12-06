/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { Link } from '@tanstack/react-router'
import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { LmmBrandMark } from '@/components/lmm-brand-mark'
import { SignOutDialog } from '@/components/sign-out-dialog'
import { Button } from '@/components/ui/button'
import { canOfferRegistration } from '@/features/auth/lib/registration'
import { useStatus } from '@/hooks/use-status'
import { useAuthStore } from '@/stores/auth-store'

import { SsmcpPage } from './index'

export function RelayHome({
  homePath = '/ssmcp',
  headerAction,
  children,
}: {
  homePath?: '/ssmcp' | '/ssmcp-preview'
  headerAction?: ReactNode
  children?: ReactNode
}) {
  const { t } = useTranslation()
  const [signOutOpen, setSignOutOpen] = useState(false)
  const signedIn = useAuthStore((state) => !!state.auth.user)
  const { status, capabilitiesReady } = useStatus()
  return (
    <div className='bg-background text-foreground min-h-dvh'>
      <header className='border-border flex flex-wrap items-center justify-between gap-4 border-b px-6 py-4'>
        <Link
          to={homePath}
          className='flex items-center gap-2.5 text-sm font-semibold'
        >
          <LmmBrandMark className='size-7 shrink-0' title='LMM SSMCP' />
          LMM SSMCP
        </Link>
        <nav className='flex flex-wrap items-center gap-2'>
          {headerAction}
          {signedIn ? (
            <>
              <Button variant='outline' onClick={() => setSignOutOpen(true)}>
                {t('Sign out')}
              </Button>
              <SignOutDialog open={signOutOpen} onOpenChange={setSignOutOpen} />
            </>
          ) : (
            <>
              <Button
                render={<Link to='/sign-in' search={{ redirect: homePath }} />}
              >
                {t('Sign in')}
              </Button>
              {canOfferRegistration(status, capabilitiesReady) && (
                <Button
                  variant='outline'
                  render={
                    <Link to='/sign-up' search={{ redirect: homePath }} />
                  }
                >
                  {t('Sign up')}
                </Button>
              )}
            </>
          )}
        </nav>
      </header>
      <main className='mx-auto w-full max-w-6xl px-4 py-8 sm:px-8'>
        {children ?? <SsmcpPage relayOnly signInRedirect={homePath} />}
      </main>
    </div>
  )
}
