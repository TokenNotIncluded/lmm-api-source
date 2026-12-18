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
import { zodResolver } from '@hookform/resolvers/zod'
import { Link } from '@tanstack/react-router'
import axios from 'axios'
import { Loader2, KeyRound } from 'lucide-react'
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { useForm } from 'react-hook-form'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import type { z } from 'zod'

import { Dialog } from '@/components/dialog'
import { PasswordInput } from '@/components/password-input'
import { Turnstile } from '@/components/turnstile'
import { Button } from '@/components/ui/button'
import {
  Form,
  FormControl,
  FormField,
  FormItem,
  FormLabel,
  FormMessage,
} from '@/components/ui/form'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { login } from '@/features/auth/api'
import { LegalConsent } from '@/features/auth/components/legal-consent'
import { OAuthProviders } from '@/features/auth/components/oauth-providers'
import { loginFormSchema } from '@/features/auth/constants'
import { useAuthRedirect } from '@/features/auth/hooks/use-auth-redirect'
import { useFederatedWechat } from '@/features/auth/hooks/use-federated-wechat'
import { useTurnstile } from '@/features/auth/hooks/use-turnstile'
import {
  completeAuthResponse,
  verifyAuthPasskey,
  reportAuthError,
} from '@/features/auth/lib/auth-completion'
import { federatedProviders } from '@/features/auth/lib/federated-oauth'
import { beginPasskeyLogin } from '@/features/auth/passkey'
import type { AuthFormProps } from '@/features/auth/types'
import { AccountClosureRecovery } from '@/features/profile/components/account-closure-recovery'
import { useStatus } from '@/hooks/use-status'
import {
  authCookieCoordinationMessage,
  authCookieRecoveryMessage,
  authCookieStorageMessage,
  getAuthCookieBlockedState,
  subscribeAuthCookieState,
} from '@/lib/auth-cookie'
import { capturePasswordLoginGuard } from '@/lib/auth-session'
import { isPasskeySupported as detectPasskeySupport } from '@/lib/passkey'
import { cn } from '@/lib/utils'

import { AccountAppealForm } from './account-appeal-form'

export function UserAuthForm({
  className,
  redirectTo,
  ...props
}: AuthFormProps) {
  const { t } = useTranslation()
  const cookieBlock = useSyncExternalStore(
    subscribeAuthCookieState,
    getAuthCookieBlockedState,
    () => null
  )
  const cookieBlocked = Boolean(cookieBlock)
  const [isLoading, setIsLoading] = useState(false)
  const [appealRefreshKey, setAppealRefreshKey] = useState(0)
  const [passkeySupport, setPasskeySupport] = useState<
    'checking' | 'supported' | 'unsupported'
  >('checking')
  const [isPasskeyLoading, setIsPasskeyLoading] = useState(false)
  const [turnstileWidgetKey, setTurnstileWidgetKey] = useState(0)
  const legalConsentErrorMessage = t('Please agree to the legal terms first')
  const loginFailedMessage = t('Login failed')

  const { status, capabilitiesReady } = useStatus()
  const passkeyLoginEnabled = Boolean(
    status?.passkey_login ?? status?.data?.passkey_login
  )
  const passwordLoginEnabled =
    (status?.password_login_enabled ??
      status?.data?.password_login_enabled ??
      true) !== false
  const showIdentifier = passwordLoginEnabled || passkeyLoginEnabled
  const {
    isTurnstileEnabled,
    turnstileSiteKey,
    turnstileToken,
    setTurnstileToken,
    resetTurnstile,
    validateTurnstile,
  } = useTurnstile()
  const { handleLoginSuccess, redirectTo2FA } = useAuthRedirect()
  const pendingLogin = useRef<AbortController | null>(null)
  useEffect(() => () => pendingLogin.current?.abort(), [])

  const hasUserAgreement = Boolean(status?.user_agreement_enabled)
  const hasPrivacyPolicy = Boolean(status?.privacy_policy_enabled)
  const requiresLegalConsent = hasUserAgreement || hasPrivacyPolicy
  const [agreedToLegal, setAgreedToLegal] = useState(!requiresLegalConsent)
  const passkeyButtonDisabled =
    cookieBlocked ||
    isLoading ||
    isPasskeyLoading ||
    passkeySupport !== 'supported' ||
    (requiresLegalConsent && !agreedToLegal)
  const hasWeChatLogin = federatedProviders(status).some(
    (provider) => provider.kind === 'wechat'
  )

  const [previousLegalConsent, setPreviousLegalConsent] =
    useState(requiresLegalConsent)
  if (previousLegalConsent !== requiresLegalConsent) {
    setPreviousLegalConsent(requiresLegalConsent)
    setAgreedToLegal(!requiresLegalConsent)
  }

  useEffect(() => {
    detectPasskeySupport()
      .then((supported) =>
        setPasskeySupport(supported ? 'supported' : 'unsupported')
      )
      .catch(() => setPasskeySupport('unsupported'))
  }, [])

  const form = useForm<z.infer<typeof loginFormSchema>>({
    resolver: zodResolver(loginFormSchema),
    defaultValues: {
      username: '',
      password: '',
    },
  })

  const {
    wechatCode,
    setWeChatCode,
    isWeChatDialogOpen,
    isWeChatSubmitting,
    wechatQrCodeUrl,
    handleOpenWeChatDialog,
    handleWeChatDialogChange,
    handleWeChatLogin,
  } = useFederatedWechat(
    status,
    agreedToLegal,
    requiresLegalConsent,
    redirectTo,
    refreshVerifiedAccountAppeal
  )

  async function onSubmit(data: z.infer<typeof loginFormSchema>) {
    if (!passwordLoginEnabled || getAuthCookieBlockedState()) return
    if (requiresLegalConsent && !agreedToLegal) {
      document.getElementById('legal-consent')?.focus()
      toast.error(legalConsentErrorMessage)
      return
    }

    if (!validateTurnstile()) return

    if (pendingLogin.current) return
    const controller = new AbortController()
    pendingLogin.current = controller
    setIsLoading(true)
    try {
      const res = await login(
        {
          username: data.username,
          password: data.password,
          turnstile: turnstileToken,
        },
        controller.signal
      )
      if (controller.signal.aborted) return

      const handled = await completeAuthResponse(res, {
        alreadyApplied: true,
        signal: controller.signal,
        onMFA: () => redirectTo2FA(redirectTo),
        onBundle: async (bundle) => {
          await handleLoginSuccess(bundle, redirectTo, true, controller.signal)
          if (!controller.signal.aborted) toast.success(t('Welcome back!'))
        },
      })
      if (!handled) {
        reportAuthError(
          res,
          t,
          loginFailedMessage,
          () => {
            setAppealRefreshKey((current) => current + 1)
            toast.error(t('This user account is disabled.'))
            return true
          },
          'password'
        )
      }
    } catch (error) {
      if (controller.signal.aborted || axios.isCancel(error)) return
      reportAuthError(
        error,
        t,
        loginFailedMessage,
        refreshVerifiedAccountAppeal,
        'password'
      )
    } finally {
      if (pendingLogin.current === controller) pendingLogin.current = null
      setTurnstileToken('')
      setTurnstileWidgetKey((current) => current + 1)
      setIsLoading(false)
    }
  }

  function refreshVerifiedAccountAppeal() {
    setAppealRefreshKey((current) => current + 1)
  }

  async function handlePasskeyLogin() {
    if (!passkeyLoginEnabled || getAuthCookieBlockedState()) return
    if (pendingLogin.current) return
    if (requiresLegalConsent && !agreedToLegal) {
      toast.error(legalConsentErrorMessage)
      return
    }

    if (passkeySupport !== 'supported') {
      if (passkeySupport === 'unsupported') {
        toast.error(t('Passkey is not supported on this device'))
      }
      return
    }

    if (!navigator?.credentials) {
      toast.error(t('Passkey is not available in this browser'))
      return
    }

    const controller = new AbortController()
    pendingLogin.current = controller
    const assertOperationCurrent = () => {
      if (controller.signal.aborted || pendingLogin.current !== controller) {
        throw new axios.CanceledError('Passkey login cancelled')
      }
    }
    const assertLoginCurrent = capturePasswordLoginGuard()
    const assertCurrent = () => {
      assertOperationCurrent()
      assertLoginCurrent()
    }
    setIsPasskeyLoading(true)
    try {
      const begin = await beginPasskeyLogin(
        form.getValues('username'),
        assertCurrent
      )
      assertCurrent()
      if (!begin.success) {
        reportAuthError(
          begin,
          t,
          t('Failed to start Passkey login'),
          refreshVerifiedAccountAppeal
        )
        return
      }

      const flowToken = begin.data?.flow_token
      if (!flowToken) {
        throw new Error(t('Login flow expired. Please sign in again.'))
      }
      const finish = await verifyAuthPasskey(
        {
          flowToken,
          options: begin.data?.options ?? begin.data,
          expiresAt: begin.data?.expires_at,
        },
        assertCurrent
      )
      assertOperationCurrent()
      if (!finish) {
        toast.info(t('Passkey login was cancelled'))
        return
      }
      const handled = await completeAuthResponse(finish, {
        alreadyApplied: true,
        signal: controller.signal,
        onMFA: () => {
          assertOperationCurrent()
          redirectTo2FA(redirectTo)
        },
        onBundle: async (bundle) => {
          assertOperationCurrent()
          await handleLoginSuccess(bundle, redirectTo, true, controller.signal)
          assertOperationCurrent()
          toast.success(t('Signed in with Passkey'))
        },
      })
      assertOperationCurrent()
      if (!handled) {
        reportAuthError(
          finish,
          t,
          t('Failed to complete Passkey login'),
          refreshVerifiedAccountAppeal
        )
      }
    } catch (error) {
      if (
        controller.signal.aborted ||
        pendingLogin.current !== controller ||
        axios.isCancel(error)
      ) {
        return
      }
      if (error instanceof DOMException && error.name === 'NotAllowedError') {
        toast.info(t('Passkey login was cancelled or timed out'))
      } else {
        reportAuthError(
          error,
          t,
          t('Passkey login failed'),
          refreshVerifiedAccountAppeal
        )
      }
    } finally {
      if (pendingLogin.current === controller) {
        pendingLogin.current = null
        if (!controller.signal.aborted) setIsPasskeyLoading(false)
      }
    }
  }

  const recoveryLink = (
    <Link
      to='/forgot-password'
      className='text-primary inline-flex min-h-11 items-center rounded-sm text-sm font-medium wrap-anywhere underline-offset-4 hover:underline focus-visible:outline-2 focus-visible:outline-offset-4'
    >
      {t('Recover account by email')}
    </Link>
  )

  const alternativeLoginMethods = (
    <>
      {passkeyLoginEnabled && (
        <div className='space-y-1'>
          <Button
            type='button'
            variant='outline'
            disabled={passkeyButtonDisabled}
            aria-busy={passkeySupport === 'checking' || isPasskeyLoading}
            onClick={handlePasskeyLogin}
            className='auth-passkey w-full'
          >
            {passkeySupport === 'checking' || isPasskeyLoading ? (
              <Loader2
                aria-hidden='true'
                className='h-4 w-4 animate-spin motion-reduce:animate-none'
              />
            ) : (
              <KeyRound aria-hidden='true' className='h-4 w-4' />
            )}
            {t('Sign in with Passkey')}
          </Button>
          <p
            role='status'
            aria-live='polite'
            className='text-muted-foreground text-center text-xs leading-5 text-pretty'
          >
            {passkeySupport === 'checking'
              ? t('Checking Passkey availability...')
              : passkeySupport === 'supported'
                ? t(
                    'Enter your username if your security key does not support account discovery.'
                  )
                : t('Passkey is not supported on this device.')}
          </p>
        </div>
      )}
    </>
  )

  return (
    <Form {...form}>
      <AccountClosureRecovery />
      <form
        onSubmit={(event) => {
          void form.handleSubmit(onSubmit)(event)
        }}
        className={cn('auth-login-form grid gap-4', className)}
        {...props}
      >
        <LegalConsent
          status={status}
          checked={agreedToLegal}
          onCheckedChange={setAgreedToLegal}
          className='scroll-my-20 border-0 bg-transparent p-0'
        />
        {showIdentifier && (
          <FormField
            control={form.control}
            name='username'
            render={({ field }) => (
              <FormItem>
                <FormLabel>{t('Username or Email')}</FormLabel>
                <FormControl>
                  <Input
                    autoComplete='username'
                    autoCapitalize='none'
                    autoCorrect='off'
                    spellCheck={false}
                    placeholder={t('Enter your username or email')}
                    {...field}
                  />
                </FormControl>
                <FormMessage />
              </FormItem>
            )}
          />
        )}

        {passwordLoginEnabled && (
          <>
            <FormField
              control={form.control}
              name='password'
              render={({ field }) => (
                <FormItem className='gap-1'>
                  <div className='-mt-2 flex flex-wrap items-center justify-between gap-x-3'>
                    <FormLabel>{t('Password')}</FormLabel>
                    {recoveryLink}
                  </div>
                  <FormControl>
                    <PasswordInput
                      autoComplete='current-password'
                      placeholder={t('Enter password')}
                      {...field}
                    />
                  </FormControl>
                  <FormMessage />
                </FormItem>
              )}
            />

            {isTurnstileEnabled && (
              <div className='mt-2'>
                <Turnstile
                  key={turnstileWidgetKey}
                  siteKey={turnstileSiteKey}
                  onVerify={setTurnstileToken}
                  onExpire={resetTurnstile}
                />
              </div>
            )}
            {cookieBlock && (
              <div
                id='password-sign-in-blocked'
                role='status'
                className='border-destructive/40 bg-destructive/5 rounded-md border p-3 text-sm leading-6'
              >
                <p className='font-semibold'>{t('Action required')}</p>
                <p>
                  {t(
                    cookieBlock === 'uncertain'
                      ? authCookieRecoveryMessage
                      : cookieBlock === 'coordination_unavailable'
                        ? authCookieCoordinationMessage
                        : authCookieStorageMessage
                  )}
                </p>
                {cookieBlock === 'uncertain' && (
                  <a
                    href='#auth-cookie-recovery'
                    className='text-primary inline-flex min-h-11 items-center rounded-sm font-medium underline underline-offset-4 focus-visible:outline-2 focus-visible:outline-offset-4'
                  >
                    {t('Recover browser session')}
                  </a>
                )}
              </div>
            )}
            <Button
              type='submit'
              aria-describedby={cookieBlocked ? 'password-sign-in-blocked' : undefined}
              className='auth-submit w-full'
              aria-busy={isLoading}
              disabled={cookieBlocked || isLoading || isPasskeyLoading}
            >
              {isLoading && (
                <Loader2
                  aria-hidden='true'
                  className='animate-spin motion-reduce:animate-none'
                />
              )}
              {t(isLoading || isPasskeyLoading ? 'Signing in...' : 'Sign in')}
            </Button>
          </>
        )}

        {alternativeLoginMethods}
        {!passwordLoginEnabled && (
          <div className='flex justify-end'>{recoveryLink}</div>
        )}
        <OAuthProviders
          onVerifiedAccountAppeal={refreshVerifiedAccountAppeal}
          status={status}
          registrationCapabilitiesReady={capabilitiesReady}
          redirectTo={redirectTo}
          acceptedLegal={agreedToLegal}
          disabled={
            cookieBlocked ||
            isLoading ||
            isPasskeyLoading ||
            (requiresLegalConsent && !agreedToLegal)
          }
          onWeChatLogin={hasWeChatLogin ? handleOpenWeChatDialog : undefined}
          isWeChatLoading={isWeChatSubmitting}
          divider={showIdentifier ? 'before' : undefined}
          featureGoogle
        />
      </form>

      {hasWeChatLogin && (
        <Dialog
          open={isWeChatDialogOpen}
          onOpenChange={handleWeChatDialogChange}
          title={t('WeChat sign in')}
          description={t(
            'Scan the QR code to follow the official account and reply with “验证码” to receive your verification code.'
          )}
          contentClassName='max-w-sm'
          headerClassName='text-left'
          contentHeight='auto'
          bodyClassName='space-y-4'
          footer={
            <>
              <Button
                type='button'
                variant='outline'
                onClick={() => handleWeChatDialogChange(false)}
                disabled={isWeChatSubmitting}
              >
                {t('Cancel')}
              </Button>
              <Button
                type='button'
                onClick={handleWeChatLogin}
                disabled={
                  cookieBlocked ||
                  isWeChatSubmitting ||
                  !wechatCode.trim() ||
                  (requiresLegalConsent && !agreedToLegal)
                }
                className='gap-2'
              >
                {isWeChatSubmitting ? (
                  <Loader2 className='h-4 w-4 animate-spin' />
                ) : null}
                {t('Confirm')}
              </Button>
            </>
          }
        >
          {wechatQrCodeUrl ? (
            <div className='flex justify-center'>
              <img
                src={wechatQrCodeUrl}
                alt={t('WeChat login QR code')}
                className='h-40 w-40 rounded-md border object-contain'
              />
            </div>
          ) : (
            <p className='text-muted-foreground text-sm'>
              {t('QR code is not configured. Please contact support.')}
            </p>
          )}
          <div className='grid gap-2'>
            <Label htmlFor='wechat-code'>{t('Verification code')}</Label>
            <Input
              id='wechat-code'
              placeholder={t('Enter the verification code')}
              value={wechatCode}
              onChange={(event) => setWeChatCode(event.target.value)}
              autoComplete='one-time-code'
            />
          </div>
        </Dialog>
      )}
      <div className='auth-account-help text-center'>
        <AccountAppealForm refreshKey={appealRefreshKey} />
      </div>
    </Form>
  )
}
