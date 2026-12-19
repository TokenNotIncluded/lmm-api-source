/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import {
  ArrowLeft,
  ArrowUpRight,
  Check,
  ChevronDown,
  Copy,
  Cable,
  Terminal,
  FolderOpen,
  RefreshCw,
} from 'lucide-react'
import { useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionPageLayout } from '@/components/layout'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Textarea } from '@/components/ui/textarea'
import { useAuthStore } from '@/stores/auth-store'

import { RelayCatalogue } from './relay-catalogue'
import { discoveryPath, isLocalRelayMetadata } from './relay-metadata'
import { RelayTraffic } from './traffic'

const projectUrl = 'https://github.com/LIghtJUNction/ssmcp'
const installers = `${projectUrl}/releases/latest/download`
const installUnix = `curl -fsSL ${installers}/install.sh | sh -s -- --version latest --dir "$HOME/.local/opt/ssmcp/bin" && export PATH="$HOME/.local/opt/ssmcp/bin:$PATH"`
const installWindows = String.raw`$f = "$env:TEMP\ssmcp-$([guid]::NewGuid()).ps1"; try { irm 'https://github.com/LIghtJUNction/ssmcp/releases/latest/download/install.ps1' -OutFile $f -ErrorAction Stop; & $f } finally { Remove-Item -LiteralPath $f -ErrorAction SilentlyContinue }`

function CopyField({
  label,
  value,
  command = false,
}: {
  label: string
  value: string
  command?: boolean
}) {
  const { t } = useTranslation()
  const id = useId()
  const field = useRef<HTMLInputElement>(null)
  const script = useRef<HTMLTextAreaElement>(null)
  const [status, setStatus] = useState<'copied' | 'failed' | null>(null)
  const copied = status === 'copied'

  useEffect(() => {
    if (!copied) return
    const timer = window.setTimeout(() => setStatus(null), 2000)
    return () => window.clearTimeout(timer)
  }, [copied])

  async function copy() {
    try {
      await navigator.clipboard.writeText(value)
      setStatus('copied')
    } catch {
      setStatus('failed')
      const target = command ? script.current : field.current
      target?.focus()
      target?.select()
    }
  }

  const action = (
    <Button
      type='button'
      variant={command ? 'outline' : 'default'}
      className='h-auto min-h-11 max-w-full gap-2 whitespace-normal'
      aria-label={t('Copy {{label}}', { label })}
      onClick={() => void copy()}
    >
      {copied ? (
        <Check
          aria-hidden='true'
          className='motion-safe:animate-in motion-safe:zoom-in-75 duration-150'
        />
      ) : (
        <Copy aria-hidden='true' />
      )}
      <span className={command ? '' : 'hidden sm:inline'}>
        {copied ? t('Copied') : t('Copy')}
      </span>
    </Button>
  )

  return (
    <div className='min-w-0 space-y-2'>
      <label
        htmlFor={id}
        className={command ? 'sr-only' : 'text-sm font-medium'}
      >
        {label}
      </label>
      {command ? (
        <>
          <Textarea
            ref={script}
            id={id}
            value={value}
            readOnly
            dir='ltr'
            onFocus={(event) => event.currentTarget.select()}
            spellCheck={false}
            className='bg-background max-h-52 min-h-36 font-mono leading-relaxed wrap-anywhere'
          />
          <div className='flex flex-wrap items-center justify-between gap-x-3 gap-y-2'>
            <Button
              variant='ghost'
              size='sm'
              className='h-auto min-h-11 min-w-0 shrink whitespace-normal'
              render={
                <a
                  href={`${projectUrl}#readme`}
                  target='_blank'
                  rel='noopener noreferrer'
                />
              }
            >
              {t('Installation guide')}
              <ArrowUpRight aria-hidden='true' data-icon='inline-end' />
            </Button>
            {action}
          </div>
        </>
      ) : (
        <div className='flex min-w-0 gap-2'>
          <Input
            ref={field}
            id={id}
            value={value}
            readOnly
            dir='ltr'
            onFocus={(event) => event.currentTarget.select()}
            spellCheck={false}
            className='bg-background min-w-0 flex-1 px-2 font-mono sm:px-3'
          />
          {action}
        </div>
      )}
      <span
        className={
          status === 'failed' ? 'text-destructive block text-sm' : 'sr-only'
        }
        role='status'
      >
        {copied
          ? t('Copied')
          : status === 'failed'
            ? t('Copy failed. Select and copy the text manually.')
            : ''}
      </span>
    </div>
  )
}

function Installer() {
  const { t } = useTranslation()
  const platforms = [
    { id: 'unix', label: t('Linux / macOS'), value: installUnix },
    { id: 'windows', label: t('Windows PowerShell'), value: installWindows },
  ]
  return (
    <Tabs defaultValue='unix' className='gap-3'>
      <TabsList
        aria-label={t('Install ssmcp')}
        className='grid h-auto! w-full grid-cols-2'
      >
        {platforms.map(({ id, label }) => (
          <TabsTrigger
            key={id}
            value={id}
            className='h-full min-h-11 min-w-0 px-1.5 wrap-anywhere whitespace-normal'
          >
            {label}
          </TabsTrigger>
        ))}
      </TabsList>
      {platforms.map(({ id, label, value }) => (
        <TabsContent
          key={id}
          value={id}
          className='motion-safe:animate-in motion-safe:fade-in duration-150'
        >
          <CopyField command label={label} value={value} />
        </TabsContent>
      ))}
    </Tabs>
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
  const available = relay.data === true && !relay.isError
  const status = relay.isPending
    ? t('Loading...')
    : relay.isError
      ? t('Unavailable')
      : available
        ? t('Available')
        : t('Not enabled')
  const retry = (
    <Button
      type='button'
      variant='outline'
      className='min-h-11'
      disabled={relay.isFetching}
      onClick={() => void relay.refetch()}
    >
      <RefreshCw
        aria-hidden
        className={relay.isFetching ? 'motion-safe:animate-spin' : undefined}
      />
      {t('Retry')}
    </Button>
  )
  if (relayOnly) {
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
            {available ? (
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
                  {t('MCP address')} · {status}
                </span>
                {!relay.isPending && retry}
              </div>
            )}
          </div>
          <RelayThreads />
        </section>
        <RelayCatalogue embedded />
        <section className='space-y-2'>
          <details className='group py-4'>
            <summary className='flex min-h-11 cursor-pointer items-center justify-between gap-2 font-medium'>
              {t('Install ssmcp')}
              <ChevronDown
                aria-hidden
                className='size-4 transition-transform group-open:rotate-180 motion-reduce:transition-none'
              />
            </summary>
            <div className='max-w-2xl pt-4 pb-3'>
              <Installer />
            </div>
          </details>
          {signedIn && (
            <details className='group py-4'>
              <summary className='flex min-h-11 cursor-pointer items-center justify-between gap-2 font-medium'>
                {t('Relay traffic')}
                <ChevronDown
                  aria-hidden
                  className='size-4 transition-transform group-open:rotate-180 motion-reduce:transition-none'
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
      <SectionPageLayout.Title>{t('SSMCP')}</SectionPageLayout.Title>
      <SectionPageLayout.Content>
        <div className='@container/ssmcp min-w-0 space-y-5'>
          <div className='flex flex-wrap items-center justify-between gap-x-3 gap-y-1'>
            <p className='text-muted-foreground text-sm'>
              {t('Mount your MCP resources')}
            </p>
            <Button
              variant='ghost'
              className='h-auto min-h-11 max-w-full whitespace-normal'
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
          <div className='grid min-w-0 gap-5 @min-[54rem]/ssmcp:grid-cols-2'>
            <Card className='min-w-0'>
              <CardHeader>
                <CardTitle className='flex flex-wrap items-center justify-between gap-2'>
                  <h2 className='flex min-w-0 items-center gap-2 wrap-anywhere'>
                    <Cable
                      aria-hidden
                      className='text-primary size-5 shrink-0'
                    />
                    {t('Connect an AI client')}
                  </h2>
                  <Badge
                    variant={
                      available
                        ? 'success'
                        : relay.isError
                          ? 'warning'
                          : 'secondary'
                    }
                    className='h-auto max-w-full whitespace-normal'
                    role='status'
                  >
                    {status}
                  </Badge>
                </CardTitle>
                {available && (
                  <CardDescription>
                    {t(
                      'Add the MCP address to your client, then sign in with your LMM API account to authorize access.'
                    )}
                  </CardDescription>
                )}
              </CardHeader>
              <CardContent className='flex flex-1 flex-col gap-5'>
                {available ? (
                  <>
                    <CopyField label={t('MCP address')} value={endpoint} />
                    <Button
                      variant='outline'
                      className='h-auto min-h-11 max-w-full self-start whitespace-normal'
                      render={<a href='/ssmcp/mounts' />}
                    >
                      <FolderOpen aria-hidden />
                      {t('Browse mounts')}
                      <ArrowUpRight aria-hidden='true' />
                    </Button>
                  </>
                ) : (
                  <div className='space-y-3'>
                    <p className='text-sm font-medium'>{t('MCP address')}</p>
                    <code
                      dir='ltr'
                      className='text-muted-foreground block font-mono text-sm wrap-anywhere'
                    >
                      {endpoint}
                    </code>
                    {!relay.isPending && retry}
                  </div>
                )}
                <details className='group mt-auto space-y-1 pt-2'>
                  <summary className='flex min-h-11 cursor-pointer items-center justify-between gap-2 text-sm font-medium focus-visible:outline-2 focus-visible:outline-offset-2'>
                    {t('What is this?')}
                    <ChevronDown
                      aria-hidden
                      className='size-4 transition-transform group-open:rotate-180 motion-reduce:transition-none'
                    />
                  </summary>
                  <p className='text-muted-foreground motion-safe:animate-in motion-safe:fade-in leading-relaxed duration-150'>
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
                  <h2 className='flex min-w-0 items-center gap-2 wrap-anywhere'>
                    <Terminal
                      aria-hidden
                      className='text-primary size-5 shrink-0'
                    />
                    {t('Install ssmcp')}
                  </h2>
                </CardTitle>
                <CardDescription>
                  {t('Copy and run the command for your device.')}
                </CardDescription>
              </CardHeader>
              <CardContent>
                <Installer />
              </CardContent>
            </Card>
          </div>
          <RelayTraffic signInRedirect={signInRedirect} />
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
