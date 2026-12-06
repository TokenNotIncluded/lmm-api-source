/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import {
  Link,
  Outlet,
  RouterProvider,
  createRootRoute,
  createRoute,
  createRouter,
  redirect,
} from '@tanstack/react-router'
import { StrictMode, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { I18nextProvider, useTranslation } from 'react-i18next'
import { z } from 'zod'

import { LmmBrandMark } from '@/components/lmm-brand-mark'
import { SignOutDialog } from '@/components/sign-out-dialog'
import { Button } from '@/components/ui/button'
import { Toaster } from '@/components/ui/sonner'
import { DirectionProvider } from '@/context/direction-provider'
import { ThemeProvider } from '@/context/theme-provider'
import { ForgotPassword } from '@/features/auth/forgot-password'
import { canOfferRegistration } from '@/features/auth/lib/registration'
import { signInSearchSchema } from '@/features/auth/lib/sign-in-search'
import { Otp } from '@/features/auth/otp'
import { ResetPasswordConfirm } from '@/features/auth/reset-password-confirm'
import { SignIn } from '@/features/auth/sign-in'
import { SignUp } from '@/features/auth/sign-up'
import { PrivacyPolicy, UserAgreement } from '@/features/legal'
import { SsmcpPage } from '@/features/ssmcp'
import { useStatus } from '@/hooks/use-status'
import { bindAuthCache, bootstrapAuthentication } from '@/lib/auth-session'
import { Route as OAuthCallbackRoute } from '@/routes/oauth/$provider'
import { useAuthStore } from '@/stores/auth-store'

import appI18n from './i18n/config'

import './styles/index.css'

function RelayHome() {
  const { t } = useTranslation()
  const [signOutOpen, setSignOutOpen] = useState(false)
  const signedIn = useAuthStore((state) => !!state.auth.user)
  const { status, capabilitiesReady } = useStatus()
  return (
    <div className='bg-background text-foreground min-h-dvh'>
      <header className='border-border flex flex-wrap items-center justify-between gap-4 border-b px-6 py-4'>
        <Link
          to='/ssmcp'
          className='flex items-center gap-2.5 text-sm font-semibold'
        >
          <LmmBrandMark className='size-7 shrink-0' title='LMM SSMCP' />
          LMM SSMCP
        </Link>
        {signedIn ? (
          <>
            <Button variant='outline' onClick={() => setSignOutOpen(true)}>
              {t('Sign out')}
            </Button>
            <SignOutDialog open={signOutOpen} onOpenChange={setSignOutOpen} />
          </>
        ) : (
          <nav className='flex flex-wrap items-center gap-2'>
            <Button
              render={<Link to='/sign-in' search={{ redirect: '/ssmcp' }} />}
            >
              {t('Sign in')}
            </Button>
            {canOfferRegistration(status, capabilitiesReady) && (
              <Button
                variant='outline'
                render={<Link to='/sign-up' search={{ redirect: '/ssmcp' }} />}
              >
                {t('Sign up')}
              </Button>
            )}
          </nav>
        )}
      </header>
      <main className='mx-auto w-full max-w-6xl px-4 py-8 sm:px-8'>
        <SsmcpPage relayOnly />
      </main>
    </div>
  )
}

const root = createRootRoute({
  component: () => (
    <>
      <Outlet />
      <Toaster />
    </>
  ),
  notFoundComponent: RelayHome,
})
const auth = createRoute({
  getParentRoute: () => root,
  id: '(auth)',
  component: Outlet,
})
const redirectSearch = z.object({ redirect: z.string().optional() })
const authRoutes = [
  createRoute({
    getParentRoute: () => auth,
    path: '/sign-in',
    validateSearch: signInSearchSchema,
    component: SignIn,
  }),
  createRoute({
    getParentRoute: () => auth,
    path: '/sign-up',
    validateSearch: redirectSearch,
    component: SignUp,
  }),
  createRoute({
    getParentRoute: () => auth,
    path: '/otp',
    validateSearch: redirectSearch,
    component: Otp,
  }),
  createRoute({
    getParentRoute: () => auth,
    path: '/forgot-password',
    component: ForgotPassword,
  }),
  createRoute({
    getParentRoute: () => auth,
    path: '/reset',
    component: ResetPasswordConfirm,
  }),
  createRoute({
    getParentRoute: () => auth,
    path: '/user/reset',
    component: ResetPasswordConfirm,
  }),
]
const router = createRouter({
  routeTree: root.addChildren([
    createRoute({
      getParentRoute: () => root,
      path: '/',
      component: RelayHome,
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/ssmcp',
      component: RelayHome,
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/dashboard/$',
      beforeLoad: () => {
        throw redirect({ to: '/ssmcp' })
      },
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/privacy-policy',
      component: PrivacyPolicy,
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/terms-of-service',
      component: UserAgreement,
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/terms',
      component: UserAgreement,
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/privacy',
      component: PrivacyPolicy,
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/user-agreement',
      component: UserAgreement,
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/oauth/$provider',
      component: OAuthCallbackRoute.options.component,
      validateSearch: OAuthCallbackRoute.options.validateSearch,
    }),
    auth.addChildren(authRoutes),
  ]),
})
document.title = 'LMM SSMCP'
const queryClient = new QueryClient()
bindAuthCache(queryClient)
void bootstrapAuthentication()
const element = document.getElementById('root')
if (!element) throw new Error('Root element not found')
createRoot(element).render(
  <StrictMode>
    <I18nextProvider i18n={appI18n}>
      <QueryClientProvider client={queryClient}>
        <DirectionProvider>
          <ThemeProvider>
            <RouterProvider router={router} />
          </ThemeProvider>
        </DirectionProvider>
      </QueryClientProvider>
    </I18nextProvider>
  </StrictMode>
)
