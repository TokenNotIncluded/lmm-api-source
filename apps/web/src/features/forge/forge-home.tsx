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
import { ArrowRight, Blocks } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { StoreIcon } from '@/components/layout/components/store-icon'
import { LmmPluginLogo } from '@/components/lmm-plugin-logo'
import { Button } from '@/components/ui/button'
import {
  CODEWHALE_INSTALL_COMMAND,
  DSH_WEB_INSTALL_PORTABLE_COMMAND,
  PI_INSTALL_LATEST_COMMAND,
} from '@/features/guide/provider-install-commands'
import { codeForTab, type CodeTab } from '@/features/home/home-code-examples'
import { CodePreview } from '@/features/home/home-code-preview'
import { HomeLanding } from '@/features/home/home-landing'
import type { ConnectionMethod } from '@/features/onboarding/next-step'
import { useAccountNextStep } from '@/features/onboarding/use-account-next-step'
import { PublicScriptsPanel } from '@/features/scripts/scripts-panel'
import { useStatus } from '@/hooks/use-status'
import { useSystemConfig } from '@/hooks/use-system-config'
import { useTopNavLinks } from '@/hooks/use-top-nav-links'
import { resolveApiBaseUrl } from '@/lib/api-base-url'
import { parseHeaderNavModulesFromStatus } from '@/lib/nav-modules'
import { useAuthStore } from '@/stores/auth-store'

import { ForgePublicShell } from './forge-public-shell'
import { PurchaseJourney } from './purchase-journey'

import './forge-home.css'

/** One source of truth for the explore console: nav row plus preview panel. */
const EXPLORE_DESTINATIONS = [
  {
    id: 'market',
    href: '/ssmcp',
    label: 'ssmcpd',
    description: 'Use community tools, or publish your own.',
  },
  {
    id: 'pricing',
    href: '/pricing',
    label: 'Models and pricing',
    description: 'Compare model capabilities and account pricing.',
  },
  {
    id: 'scripts',
    href: '/scripts',
    label: 'Public scripts',
    description: 'Use the reviewed installation and setup scripts.',
  },
  {
    id: 'security',
    href: '/security',
    label: 'Security',
    description: 'Review account and platform security controls.',
  },
] as const

function useCopyFeedback() {
  const [copied, setCopied] = useState(false)
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
      clearTimeout(timer.current)
    }
  }, [])
  const copy = async (value: string) => {
    clearTimeout(timer.current)
    try {
      await navigator.clipboard.writeText(value)
      if (!mounted.current) return
      setCopied(true)
      timer.current = setTimeout(() => setCopied(false), 1400)
    } catch {
      if (mounted.current) setCopied(false)
    }
  }
  return { copied, copy }
}

export function ForgeHome() {
  const { t, i18n } = useTranslation()
  const [connectionMethod, setConnectionMethod] =
    useState<ConnectionMethod>('oauth')
  const { nextStep } = useAccountNextStep(connectionMethod)
  const actionLabel =
    {
      'Sign in to get started': t('Sign in'),
      'View access request status': t('View progress'),
      'Revise access request': t('Edit request'),
      'Request API access': t('Request access'),
      'Check API access status': t('Check access'),
      'Open dashboard': t('Open console'),
      'Choose your client': t('Choose a client'),
      'Create your first API key': t('Create API key'),
      'Continue client setup': t('Continue setup'),
    }[nextStep.label] ?? t(nextStep.label)
  const user = useAuthStore((state) => state.auth.user)
  const { status, loading: statusLoading } = useStatus()
  const apiBaseUrl = status
    ? resolveApiBaseUrl(
        status.server_address,
        typeof window === 'undefined' ? '' : window.location.origin
      )
    : null
  const { systemName, footerHtml } = useSystemConfig()
  const navLinks = useTopNavLinks('public')
  const navigation = parseHeaderNavModulesFromStatus(status)
  const pricingLink = navLinks.find((link) => link.href === '/pricing')
  const visibleDestinations = EXPLORE_DESTINATIONS.filter(
    (destination) =>
      destination.id === 'market' ||
      navLinks.some((link) => link.href === destination.href)
  ).map((destination) => {
    const link = navLinks.find((item) => item.href === destination.href)
    return {
      ...destination,
      href: link?.requiresAuth
        ? `/sign-in?redirect=${encodeURIComponent(link.href)}`
        : destination.href,
    }
  })
  const rootRef = useRef<HTMLElement>(null)
  const [codeTab, setCodeTab] = useState<CodeTab>('Chat')
  const [activeExplore, setActiveExplore] = useState('market')
  const piCopy = useCopyFeedback()
  const dshCopy = useCopyFeedback()
  const codewhaleCopy = useCopyFeedback()
  const codeCopy = useCopyFeedback()
  const snippet = apiBaseUrl ? codeForTab(codeTab, apiBaseUrl) : ''
  const presetLanguage = i18n.resolvedLanguage || i18n.language || 'en'
  useEffect(() => {
    const root = rootRef.current
    if (!root) return
    let disposed = false
    let release = () => {}
    root.dataset.motion = 'loading'
    void import('@/features/home/home-motion')
      .then(({ mountHomeMotion }) => {
        if (!disposed) release = mountHomeMotion(root)
      })
      .catch(() => {
        if (!disposed) root.dataset.motion = 'static'
      })
    return () => {
      disposed = true
      release()
    }
  }, [presetLanguage, connectionMethod])

  return (
    <ForgePublicShell>
      <HomeLanding
        rootRef={rootRef}
        brandName={systemName}
        footerHtml={footerHtml}
        apiBaseUrl={apiBaseUrl}
        navigation={navigation}
        connectionMethod={connectionMethod}
        onConnectionMethodChange={setConnectionMethod}
        t={t}
        toolMarketAction={
          <Button size='lg' render={<Link to='/ssmcp' />}>
            <Blocks data-icon='inline-start' aria-hidden='true' />
            {t('Open ssmcpd')}
            <ArrowRight data-icon='inline-end' aria-hidden='true' />
          </Button>
        }
        primaryAction={
          <Button
            size='lg'
            variant='outline'
            className='lmm-account-action'
            render={
              <Link
                data-account-action
                to={nextStep.to}
                search={
                  nextStep.to === '/sign-in'
                    ? { redirect: '/dashboard' }
                    : undefined
                }
              />
            }
          >
            {actionLabel}
            <ArrowRight data-icon='inline-end' />
          </Button>
        }
        storeAction={
          <Button size='lg' render={<Link to='/store' />}>
            <StoreIcon data-icon='inline-start' aria-hidden='true' />
            {t('Browse products')}
          </Button>
        }
        pricingAction={
          pricingLink ? (
            <Link
              to={pricingLink.requiresAuth ? '/sign-in' : '/pricing'}
              search={
                pricingLink.requiresAuth ? { redirect: '/pricing' } : undefined
              }
              className='lmm-text-link'
            >
              {t('View pricing')}
              <ArrowRight aria-hidden='true' />
            </Link>
          ) : null
        }
        topUpAction={
          user ? (
            <Link to='/wallet' className='lmm-text-link lmm-topup-link'>
              {t('Top up')}
              <ArrowRight aria-hidden='true' />
            </Link>
          ) : null
        }
        code={
          <CodePreview
            t={t}
            tab={codeTab}
            copied={codeCopy.copied}
            code={snippet}
            loading={statusLoading}
            onTabChange={setCodeTab}
            onCopy={() => {
              if (snippet) void codeCopy.copy(snippet)
            }}
          />
        }
        oauthClients={
          <div className='lmm-provider-list'>
            <section className='lmm-provider-item'>
              <div className='lmm-provider-heading'>
                <div className='flex items-center gap-2.5'>
                  <LmmPluginLogo plugin='pi' />
                  <strong>Pi</strong>
                </div>
                <span>OAuth 2.0 / PKCE</span>
              </div>
              <p className='lmm-pi-description'>
                {t(
                  'Install the plugin, sign in, pick a model. No API key to paste.'
                )}
              </p>
              <div className='lmm-pi-command'>
                <code>{PI_INSTALL_LATEST_COMMAND}</code>
                <Button
                  type='button'
                  variant='outline'
                  size='sm'
                  onClick={() => void piCopy.copy(PI_INSTALL_LATEST_COMMAND)}
                  aria-label={t('Copy Pi install command')}
                >
                  <span aria-live='polite'>
                    {piCopy.copied ? t('Copied') : t('Copy')}
                  </span>
                </Button>
              </div>
              {navigation.developers && (
                <a href='/developers' className='lmm-text-link'>
                  {t('Read the Pi OAuth setup steps')}
                  <ArrowRight aria-hidden='true' />
                </a>
              )}
            </section>

            <section className='lmm-provider-item'>
              <div className='lmm-provider-heading'>
                <div className='flex items-center gap-2.5'>
                  <LmmPluginLogo plugin='dsh' />
                  <strong>DSH</strong>
                </div>
                <span>OAuth 2.0 / PKCE</span>
              </div>
              <p className='lmm-pi-description'>{t('Install DSH plugin')}</p>
              <div className='lmm-pi-command'>
                <code>{DSH_WEB_INSTALL_PORTABLE_COMMAND}</code>
                <Button
                  type='button'
                  variant='outline'
                  size='sm'
                  onClick={() =>
                    void dshCopy.copy(DSH_WEB_INSTALL_PORTABLE_COMMAND)
                  }
                  aria-label={`${t('Copy')} DSH`}
                >
                  <span aria-live='polite'>
                    {dshCopy.copied ? t('Copied') : t('Copy')}
                  </span>
                </Button>
              </div>
              {navigation.developers && (
                <a href='/developers' className='lmm-text-link'>
                  {t('Open guide')}
                  <ArrowRight aria-hidden='true' />
                </a>
              )}
            </section>

            <section className='lmm-provider-item'>
              <div className='lmm-provider-heading'>
                <div className='flex items-center gap-2.5'>
                  <LmmPluginLogo plugin='codewhale' />
                  <strong>Codewhale</strong>
                </div>
                <span>Companion adapter</span>
              </div>
              <p className='lmm-pi-description'>
                {t('Client install required')} · OAuth
              </p>
              <div className='lmm-pi-command'>
                <code>{CODEWHALE_INSTALL_COMMAND}</code>
                <Button
                  type='button'
                  variant='outline'
                  size='sm'
                  onClick={() =>
                    void codewhaleCopy.copy(CODEWHALE_INSTALL_COMMAND)
                  }
                  aria-label={`${t('Copy')} Codewhale`}
                >
                  <span aria-live='polite'>
                    {codewhaleCopy.copied ? t('Copied') : t('Copy')}
                  </span>
                </Button>
              </div>
              <a
                href='https://github.com/TokenNotIncluded/codewhale-lmm-provider'
                target='_blank'
                rel='noreferrer'
                className='lmm-text-link'
              >
                Codewhale
                <ArrowRight aria-hidden='true' />
              </a>
            </section>

            <p className='lmm-webmcp-note'>
              <strong>{t('WebMCP tools for compatible browsers')}</strong>{' '}
              {t('Let your browser agent read prices and open pages.')}
            </p>
          </div>
        }
        explore={
          <div className='lmm-explore-console'>
            <nav
              className='lmm-destinations'
              aria-label={t('Explore {{brand}}', { brand: systemName })}
            >
              {visibleDestinations.map((destination) => {
                return (
                  <a
                    key={destination.id}
                    href={destination.href}
                    data-preview-active={
                      activeExplore === destination.id || undefined
                    }
                    onMouseEnter={() => setActiveExplore(destination.id)}
                    onFocus={() => setActiveExplore(destination.id)}
                    onClick={() => setActiveExplore(destination.id)}
                  >
                    <span>
                      <strong>{t(destination.label)}</strong>
                      <span className='lmm-destination-description'>
                        {t(destination.description)}
                      </span>
                    </span>
                    <ArrowRight aria-hidden='true' />
                  </a>
                )
              })}
            </nav>
            <div className='lmm-explore-preview' aria-live='polite'>
              {(() => {
                const index = Math.max(
                  0,
                  visibleDestinations.findIndex(
                    (destination) => destination.id === activeExplore
                  )
                )
                const active =
                  visibleDestinations[index] ?? visibleDestinations[0]
                return (
                  <>
                    <strong>{t(active.label)}</strong>
                    <p>{t(active.description)}</p>
                  </>
                )
              })()}
            </div>
          </div>
        }
        scripts={navigation.scripts ? <PublicScriptsPanel /> : null}
        purchase={<PurchaseJourney />}
      />
    </ForgePublicShell>
  )
}
