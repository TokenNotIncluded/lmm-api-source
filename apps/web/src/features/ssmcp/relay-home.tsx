/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { Link, useLocation } from '@tanstack/react-router'
import { ArrowUpRight } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { LmmBrandMark } from '@/components/lmm-brand-mark'
import { SignOutDialog } from '@/components/sign-out-dialog'
import { Button } from '@/components/ui/button'
import { canOfferRegistration } from '@/features/auth/lib/registration'
import { useStatus } from '@/hooks/use-status'
import { useAuthStore } from '@/stores/auth-store'

import { SsmcpPage } from './index'
import { relayAuthTarget } from './relay-navigation'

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
  const preview = homePath === '/ssmcp-preview'
  const href = useLocation({ select: (location) => location.href })
  const redirect = relayAuthTarget(href, window.location.origin, homePath)
  return (
    <div className='bg-background text-foreground min-h-dvh dark:bg-[#0a0c10]'>
      <div className='mx-auto flex min-h-dvh w-full max-w-5xl flex-col px-5 sm:px-10'>
        <header className='flex min-h-16 flex-wrap items-center justify-between gap-x-3 gap-y-1 py-3'>
          <Link
            to={homePath}
            className='flex items-center gap-2 text-base font-semibold tracking-tight'
          >
            <LmmBrandMark className='text-primary size-6 shrink-0' />
            LMM SSMCP
          </Link>
          <nav className='flex flex-wrap items-center gap-4 text-sm'>
            <a
              className='hover:text-primary py-2 font-medium'
              href={preview ? '#mainland-store' : '/store'}
            >
              {t('Store')}
            </a>
            {signedIn ? (
              <>
                <button
                  type='button'
                  className='text-muted-foreground hover:text-foreground cursor-pointer py-2'
                  onClick={() => setSignOutOpen(true)}
                >
                  {t('Sign out')}
                </button>
                <SignOutDialog
                  open={signOutOpen}
                  onOpenChange={setSignOutOpen}
                />
              </>
            ) : (
              <>
                <Button
                  size='sm'
                  className='rounded-full px-4'
                  render={<Link to='/sign-in' search={{ redirect }} />}
                >
                  {t('Sign in')}
                </Button>
              </>
            )}
          </nav>
        </header>
        <main className='flex-1 py-7 sm:py-12'>
          {children ?? <SsmcpPage relayOnly signInRedirect={redirect} />}
        </main>
        <footer className='text-muted-foreground flex flex-wrap items-center gap-x-5 gap-y-3 py-7 text-xs'>
          <a className='hover:text-foreground' href='/terms-of-service'>
            {t('Terms of Service')}
          </a>
          <a className='hover:text-foreground' href='/privacy-policy'>
            {t('Privacy Policy')}
          </a>
          {!signedIn && canOfferRegistration(status, capabilitiesReady) && (
            <Link
              className='hover:text-foreground'
              to='/sign-up'
              search={{ redirect }}
            >
              {t('Sign up')}
            </Link>
          )}
          <a
            className='hover:text-foreground inline-flex items-center gap-1'
            href='https://github.com/LIghtJUNction/ssmcp'
            target='_blank'
            rel='noopener noreferrer'
          >
            GitHub <ArrowUpRight aria-hidden className='size-3' />
          </a>
          <div className='ms-auto'>{headerAction}</div>
        </footer>
      </div>
    </div>
  )
}
