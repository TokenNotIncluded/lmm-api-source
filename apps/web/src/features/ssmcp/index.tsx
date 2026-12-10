/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { ArrowLeft, ArrowUpRight, Check, ChevronDown, Copy } from 'lucide-react'
import { useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionPageLayout } from '@/components/layout'
import { Button } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { useAuthStore } from '@/stores/auth-store'

import { RelayCatalogue } from './relay-catalogue'
import { discoveryPath, isLocalRelayMetadata } from './relay-metadata'
import { RelayTraffic } from './traffic'

const projectUrl = 'https://github.com/LIghtJUNction/ssmcp'
const installers = `${projectUrl}/releases/latest/download`
const installUnix = `curl -fsSL ${installers}/install.sh | sh -s -- --version latest --dir "$HOME/.local/opt/ssmcp/bin" && export PATH="$HOME/.local/opt/ssmcp/bin:$PATH"`
const installWindows = String.raw`$bin = Join-Path $HOME 'ssmcp\bin'; & ([scriptblock]::Create((irm '${installers}/install.ps1'))) -Version latest -InstallDir $bin -NoModifyPath; $env:Path = "$bin;$env:Path"`

function CopyField({ label, value }: { label: string; value: string }) {
  const { t } = useTranslation()
  const id = useId()
  const field = useRef<HTMLInputElement>(null)
  const [copied, setCopied] = useState<string>()

  async function copy() {
    try {
      await navigator.clipboard.writeText(value)
      setCopied(value)
    } catch {
      field.current?.focus()
      field.current?.select()
    }
  }

  return (
    <div className='min-w-0 space-y-2'>
      <label htmlFor={id} className='text-sm font-medium'>
        {label}
      </label>
      <div className='flex min-w-0 gap-2'>
        <Input
          ref={field}
          id={id}
          value={value}
          readOnly
          dir='ltr'
          onFocus={(event) => event.currentTarget.select()}
          spellCheck={false}
          className='min-w-0 flex-1 px-2 font-mono text-xs! sm:px-3 sm:text-sm!'
        />
        <Button
          variant='outline'
          aria-label={t('Copy {{label}}', { label })}
          onClick={() => void copy()}
        >
          {copied === value ? (
            <Check aria-hidden='true' />
          ) : (
            <Copy aria-hidden='true' />
          )}
          <span className='hidden sm:inline'>
            {copied === value ? t('Copied') : t('Copy')}
          </span>
        </Button>
      </div>
      <span className='sr-only' role='status'>
        {copied === value ? t('Copied') : ''}
      </span>
    </div>
  )
}

export function SsmcpPage({
  relayOnly = false,
  signInRedirect,
}: {
  relayOnly?: boolean
  signInRedirect?: string
}) {
  const { t } = useTranslation()
  const signedIn = useAuthStore((state) => !!state.auth.user)
  const origin = window.location.origin
  const endpoint = new URL('/mcp', origin).href
  const relay = useQuery({
    queryKey: ['ssmcp-relay-discovery', endpoint],
    retry: false,
    queryFn: async ({ signal }) => {
      const response = await fetch(discoveryPath, {
        credentials: 'omit',
        redirect: 'error',
        signal,
      })
      if (response.status === 404) return false
      if (!response.ok) throw new Error('MCP discovery is unavailable')
      if (
        !response.headers.get('content-type')?.startsWith('application/json')
      ) {
        return false
      }
      return isLocalRelayMetadata(await response.json(), origin)
    },
  })
  if (relayOnly) {
    const preview = signInRedirect === '/ssmcp-preview'
    return (
      <div className='space-y-9 sm:space-y-12'>
        <section className='relative isolate grid min-w-0 items-center gap-5 py-2 sm:py-7 md:grid-cols-[minmax(0,1.2fr)_1fr]'>
          <div className='min-w-0 space-y-5'>
            <h1 className='max-w-[15em] text-[clamp(1.75rem,5vw,3.25rem)] leading-[1.18] font-semibold tracking-tight text-balance'>
              {t('Use tools across devices')}
            </h1>
            <p className='text-muted-foreground max-w-[38ch] text-sm leading-6 sm:text-base'>
              {t(
                'Add the MCP address to your client, then sign in with your LMM API account to authorize access.'
              )}
            </p>
            {relay.data === true && !relay.isError ? (
              <div className='max-w-md space-y-4'>
                <CopyField label={t('MCP address')} value={endpoint} />
                <Button
                  className='rounded-full px-5'
                  render={<a href='/ssmcp/mounts' />}
                >
                  {t('Browse mounts')}
                  <ArrowUpRight aria-hidden='true' />
                </Button>
              </div>
            ) : (
              <div className='flex flex-wrap items-center gap-3 text-sm'>
                <span role='status' className='text-muted-foreground'>
                  {t('MCP address')} ·{' '}
                  {relay.isPending
                    ? t('Loading...')
                    : relay.isError
                      ? t('Unavailable')
                      : t('Not enabled')}
                </span>
                {(relay.isError || relay.data === false) && (
                  <Button
                    variant='ghost'
                    size='sm'
                    onClick={() => void relay.refetch()}
                  >
                    {t('Retry')}
                  </Button>
                )}
              </div>
            )}
          </div>
          <RelayThreads />
        </section>
        <RelayCatalogue embedded preview={preview} />
        <section className='border-border/60 divide-border/60 divide-y border-y'>
          <details className='group py-4'>
            <summary className='flex min-h-9 cursor-pointer items-center justify-between gap-2 font-medium'>
              {t('Install ssmcp')}
              <ChevronDown
                aria-hidden
                className='size-4 transition-transform group-open:rotate-180'
              />
            </summary>
            <div className='grid min-w-0 gap-5 pt-4 pb-3 sm:grid-cols-2'>
              <CopyField label={t('Linux / macOS')} value={installUnix} />
              <CopyField
                label={t('Windows PowerShell')}
                value={installWindows}
              />
              <a
                href={`${projectUrl}#readme`}
                className='text-primary inline-flex items-center gap-1 text-sm'
              >
                {t('Installation guide')}
                <ArrowUpRight aria-hidden className='size-4' />
              </a>
            </div>
          </details>
          {signedIn && (
            <details className='group py-4'>
              <summary className='flex min-h-9 cursor-pointer items-center justify-between gap-2 font-medium'>
                {t('Relay traffic')}
                <ChevronDown
                  aria-hidden
                  className='size-4 transition-transform group-open:rotate-180'
                />
              </summary>
              <RelayTraffic purchaseEnabled={false} compact />
            </details>
          )}
        </section>
      </div>
    )
  }
  return (
    <SectionPageLayout>
      <SectionPageLayout.Breadcrumb>
        <Button
          variant='ghost'
          size='sm'
          render={
            <Link to='/dashboard/$section' params={{ section: 'overview' }} />
          }
        >
          <ArrowLeft aria-hidden='true' />
          {t('Back to console')}
        </Button>
      </SectionPageLayout.Breadcrumb>
      <SectionPageLayout.Title>ssmcpd</SectionPageLayout.Title>
      <SectionPageLayout.Content>
        <div className='@container/ssmcp min-w-0 space-y-5'>
          <div className='flex flex-wrap items-center justify-between gap-3'>
            <p className='text-muted-foreground text-sm'>
              {t('Mount your MCP resources')}
            </p>
            <div className='flex flex-wrap items-center gap-2'>
              {relay.data === true && (
                <Button variant='outline' render={<a href='/ssmcp/mounts' />}>
                  {t('Browse mounts')}
                </Button>
              )}
              <Button
                variant='outline'
                render={
                  <a
                    href={projectUrl}
                    target='_blank'
                    rel='noopener noreferrer'
                  />
                }
              >
                {t('View SSMCP on GitHub')}
                <ArrowUpRight aria-hidden='true' data-icon='inline-end' />
              </Button>
            </div>
          </div>
          <div className='grid min-w-0 gap-5 @min-[54rem]/ssmcp:grid-cols-[minmax(0,1fr)_minmax(0,1fr)] @min-[54rem]/ssmcp:items-start'>
            <Card className='min-w-0'>
              <CardHeader>
                <CardTitle>
                  <h2>{t('Connect an AI client')}</h2>
                </CardTitle>
                {relay.data === true && (
                  <CardDescription>
                    {t(
                      'Add the MCP address to your client, then sign in with your LMM API account to authorize access.'
                    )}
                  </CardDescription>
                )}
              </CardHeader>
              <CardContent className='space-y-5'>
                {relay.data === true && !relay.isError ? (
                  <CopyField label={t('MCP address')} value={endpoint} />
                ) : (
                  <div className='space-y-2'>
                    <p className='text-sm font-medium'>{t('MCP address')}</p>
                    <code dir='ltr' className='font-mono text-sm'>
                      {endpoint}
                    </code>
                    <p role='status' className='text-muted-foreground text-sm'>
                      {relay.isPending
                        ? t('Loading...')
                        : relay.isError
                          ? t('Unavailable')
                          : t('Not enabled')}
                    </p>
                    {relay.isError && (
                      <Button
                        variant='outline'
                        size='sm'
                        onClick={() => void relay.refetch()}
                      >
                        {t('Retry')}
                      </Button>
                    )}
                  </div>
                )}
                <details className='border-border/60 space-y-3 border-t pt-4'>
                  <summary className='cursor-pointer text-sm font-medium focus-visible:outline-2 focus-visible:outline-offset-2'>
                    {t('What is this?')}
                  </summary>
                  <p className='text-muted-foreground leading-relaxed'>
                    {t(
                      'Run ssmcp on any device to gather your resources and mount them on a cloud MCP server. Any AI client that supports MCP can access the resources you authorize.'
                    )}
                  </p>
                </details>
              </CardContent>
            </Card>
            <Card className='min-w-0'>
              <CardHeader>
                <CardTitle>
                  <h2>{t('Install ssmcp')}</h2>
                </CardTitle>
                <CardDescription>
                  {t('Copy and run the command for your device.')}
                </CardDescription>
              </CardHeader>
              <CardContent className='space-y-5'>
                <CopyField label={t('Linux / macOS')} value={installUnix} />
                <CopyField
                  label={t('Windows PowerShell')}
                  value={installWindows}
                />
                <div className='border-border/60 space-y-4 border-t pt-4'>
                  <Button
                    variant='ghost'
                    size='sm'
                    render={<a href={`${projectUrl}#readme`} />}
                  >
                    {t('Installation guide')}
                    <ArrowUpRight aria-hidden='true' data-icon='inline-end' />
                  </Button>
                </div>
              </CardContent>
            </Card>
          </div>
          <Card>
            <CardHeader>
              <CardTitle>
                <h2>{t('Use cases')}</h2>
              </CardTitle>
            </CardHeader>
            <CardContent className='grid gap-5 @min-[54rem]/ssmcp:grid-cols-3'>
              <div className='space-y-1.5'>
                <h3 className='text-sm font-medium'>
                  {t('Remote development')}
                </h3>
                <p className='text-muted-foreground text-sm leading-relaxed'>
                  {t(
                    'Use p2mcp to connect an MCP client on another device to Codex or Claude Code on your development computer.'
                  )}
                </p>
              </div>
              <div className='space-y-1.5'>
                <h3 className='text-sm font-medium'>
                  {t('Use tools across devices')}
                </h3>
                <p className='text-muted-foreground text-sm leading-relaxed'>
                  {t(
                    'Publish tools from your computer and servers under one account, then browse the mounts by device.'
                  )}
                </p>
              </div>
              <div className='space-y-1.5'>
                <h3 className='text-sm font-medium'>
                  {t('Reuse existing MCP servers')}
                </h3>
                <p className='text-muted-foreground text-sm leading-relaxed'>
                  {t(
                    'Import the MCP servers you already configured and make them available to another client through the relay.'
                  )}
                </p>
              </div>
            </CardContent>
          </Card>
          <RelayTraffic signInRedirect={signInRedirect} />
        </div>
      </SectionPageLayout.Content>
    </SectionPageLayout>
  )
}

// A static point weave echoes the full site's sculpture with no canvas or timer.
function RelayThreads() {
  return (
    <svg
      aria-hidden='true'
      focusable='false'
      viewBox='0 0 360 220'
      className='pointer-events-none absolute -end-1 top-[-18px] -z-10 w-28 text-blue-600/35 md:static md:w-full md:text-blue-600/85 dark:text-blue-300/40 dark:md:text-blue-300/90'
      fill='none'
      stroke='currentColor'
      strokeLinecap='round'
    >
      {Array.from({ length: 36 }, (_, i) => {
        const angle = (i * Math.PI) / 18
        const x = 48 + 22 * Math.cos(angle)
        const y = 110 + 69 * Math.sin(angle)
        return (
          <path
            key={i}
            d={`M${x} ${y} C 123 ${y - 80}, 234 ${286 - y}, ${360 - x} ${220 - y}`}
            strokeWidth={1.65 + 0.65 * Math.cos(angle)}
            strokeDasharray='0.1 5.2'
            opacity={0.65 + 0.32 * Math.sin(angle)}
          />
        )
      })}
    </svg>
  )
}
