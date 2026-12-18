/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import {
  Navigate,
  Outlet,
  RouterProvider,
  createRootRoute,
  createRoute,
  createRouter,
  redirect,
  useNavigate,
} from '@tanstack/react-router'
import { StrictMode, useEffect } from 'react'
import { createRoot } from 'react-dom/client'
import { I18nextProvider } from 'react-i18next'
import { z } from 'zod'

import { AuthBootstrapPending } from '@/components/auth-bootstrap-pending'
import { AuthCookieRecovery } from '@/components/auth-cookie-recovery'
import { PageLoadingState } from '@/components/loading-state'
import { Toaster } from '@/components/ui/sonner'
import { DirectionProvider } from '@/context/direction-provider'
import { ThemeProvider } from '@/context/theme-provider'
import { ForgotPassword } from '@/features/auth/forgot-password'
import { isOAuthBindPopupLocation } from '@/features/auth/lib/oauth-callback-mode'
import { signInSearchSchema } from '@/features/auth/lib/sign-in-search'
import { Otp } from '@/features/auth/otp'
import { ResetPasswordConfirm } from '@/features/auth/reset-password-confirm'
import { SignIn } from '@/features/auth/sign-in'
import { SignUp } from '@/features/auth/sign-up'
import { GeneralError } from '@/features/errors/general-error'
import { PrivacyPolicy, UserAgreement } from '@/features/legal'
import { RelayHome } from '@/features/ssmcp/relay-home'
import {
  relayAuthTarget,
  relayWalletRedirect,
} from '@/features/ssmcp/relay-navigation'
import {
  RelayStore,
  RelayStoreClaim,
  RelayStoreProduct,
  RelayStoreOrders,
} from '@/features/ssmcp/store'
import {
  AuthBootstrapPendingError,
  waitForProtectedAuthentication,
} from '@/lib/auth-bootstrap-navigation'
import { bindAuthCache, bootstrapAuthentication } from '@/lib/auth-session'
import { createAuthSessionReconciler } from '@/lib/auth-session-reconcile'
import { subscribeAuthSessionEvents } from '@/lib/auth-session-sync'
import { Route as OAuthCallbackRoute } from '@/routes/oauth/$provider'
import { Route as StoreProductRoute } from '@/routes/store/products/$productId'
import { useAuthStore } from '@/stores/auth-store'

import appI18n from './i18n/config'

import './styles/index.css'

export function RelayRoot() {
  const navigate = useNavigate()
  useEffect(() => {
    const reconciler = createAuthSessionReconciler({
      reload: () => window.location.reload(),
      signedOut: () => {
        void navigate({ to: '/sign-in', replace: true })
      },
    })
    const unsubscribe = subscribeAuthSessionEvents((event) => {
      if (
        isOAuthBindPopupLocation(
          window.location.pathname,
          window.location.search
        )
      ) {
        return
      }
      void reconciler.handle(event)
    })
    return () => {
      reconciler.dispose()
      unsubscribe()
    }
  }, [navigate])
  return (
    <>
      <AuthCookieRecovery id='auth-cookie-recovery' />
      <Outlet />
      <Toaster />
    </>
  )
}

const root = createRootRoute({
  component: RelayRoot,
  notFoundComponent: () => <Navigate to='/ssmcp' replace />,
  errorComponent: ({ error }) =>
    error instanceof AuthBootstrapPendingError ? (
      <AuthBootstrapPending error={error} />
    ) : (
      <GeneralError error={error} />
    ),
})
const auth = createRoute({
  getParentRoute: () => root,
  id: '(auth)',
  component: Outlet,
})
const protectedRoute = createRoute({
  getParentRoute: () => root,
  id: 'relay-account',
  component: Outlet,
  beforeLoad: async ({ location, abortController }) => {
    await waitForProtectedAuthentication(
      bootstrapAuthentication(),
      location.href,
      abortController.signal
    )
    const { auth } = useAuthStore.getState()
    if (auth.bootstrapState !== 'complete') {
      throw new Error('Authentication could not be checked. Please retry.')
    }
    if (!auth.user || !auth.accessToken) {
      throw redirect({
        to: '/sign-in',
        search: {
          redirect: relayAuthTarget(location.href, window.location.origin),
        },
        replace: true,
      })
    }
  },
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
  defaultPendingComponent: PageLoadingState,
  defaultPendingMinMs: 0,
  routeTree: root.addChildren([
    createRoute({
      getParentRoute: () => root,
      path: '/',
      beforeLoad: () => {
        throw redirect({ to: '/ssmcp', replace: true })
      },
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/ssmcp',
      component: () => <RelayHome />,
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/store/products/$productId',
      validateSearch: StoreProductRoute.options.validateSearch,
      component: RelayStoreProduct,
    }),
    createRoute({
      getParentRoute: () => root,
      path: '/store',
      component: RelayStore,
    }),
    protectedRoute.addChildren([
      ...['/store/payment', '/wallet'].map((path) =>
        createRoute({
          getParentRoute: () => protectedRoute,
          path,
          beforeLoad: ({ location }) => {
            // Read the unparsed query before the router turns 1e3 into 1000.
            const search =
              window.location.pathname === location.pathname
                ? window.location.search
                : location.searchStr
            throw redirect(relayWalletRedirect(path, search))
          },
        })
      ),
      createRoute({
        getParentRoute: () => protectedRoute,
        path: '/store/orders',
        component: RelayStoreOrders,
      }),
      createRoute({
        getParentRoute: () => protectedRoute,
        path: '/store/claim/$token',
        component: RelayStoreClaim,
      }),
    ]),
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
