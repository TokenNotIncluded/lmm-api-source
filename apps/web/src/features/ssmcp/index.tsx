/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { skipToken, useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { ArrowLeft, ArrowUpRight, Copy, FolderTree } from 'lucide-react'
import { useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { z } from 'zod'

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
import {
  ACCOUNT_PROVIDER_ISSUERS,
  readAccountLinks,
} from '@/features/profile/account-links-api'
import { useAuthStore } from '@/stores/auth-store'

import { RelayTraffic } from './traffic'

const relayOrigin = new URL('https://ssmcp.lmm.best')
const endpoint = new URL('/mcp', relayOrigin).href
const relayIdentityUrl = new URL('/account/identity', relayOrigin).href
const relayAccountUrl = new URL('/account', relayOrigin).href
const relaySettingsUrl = new URL('/account/settings', relayOrigin).href

const relayIdentity = z.object({
  subject: z.string(),
  handle: z
    .string()
    .regex(/^[a-z][a-z0-9_-]{1,30}[a-z0-9]$/)
    .nullable(),
  display_name: z.string(),
})
const installers =
  'https://github.com/LIghtJUNction/ssmcp/releases/latest/download'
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
    <div className='space-y-2'>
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
          className='min-w-0 flex-1 font-mono'
        />
        <Button
          variant='outline'
          aria-label={t('Copy {{label}}', { label })}
          onClick={() => void copy()}
        >
          <Copy aria-hidden='true' />
          {copied === value ? t('Copied') : t('Copy')}
        </Button>
      </div>
      <span className='sr-only' role='status'>
        {copied === value ? t('Copied') : ''}
      </span>
    </div>
  )
}

function PublisherCommand() {
  const { t } = useTranslation()
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  const links = useQuery({
    queryKey: ['ssmcp-publisher-identity', userId, sessionId],
    retry: false,
    queryFn:
      userId && sessionId
        ? () => readAccountLinks({ userId, sessionId })
        : skipToken,
  })
  const linked = links.data?.links.find(
    (link) =>
      link.active &&
      link.issuer === ACCOUNT_PROVIDER_ISSUERS.github &&
      /^[1-9][0-9]{0,19}$/.test(link.subject)
  )

  const subject = linked?.subject
  const relay = useQuery({
    queryKey: ['ssmcp-relay-account', userId, sessionId, subject],
    retry: false,
    refetchOnWindowFocus: 'always',
    queryFn: subject
      ? async ({ signal }) => {
          const response = await fetch(relayIdentityUrl, {
            credentials: 'include',
            redirect: 'error',
            signal,
          })
          if (response.status === 401) return null
          if (!response.ok) throw new Error('Could not read the relay identity')
          const identity = relayIdentity.parse(await response.json())
          return identity.subject === subject ? identity : null
        }
      : skipToken,
  })

  if (!userId || !sessionId)
    return (
      <Button
        variant='outline'
        render={<Link to='/sign-in' search={{ redirect: '/ssmcp' }} />}
      >
        {t('Sign in to get your connection command')}
      </Button>
    )
  if (links.isPending) return <p role='status'>{t('Loading...')}</p>
  if (links.isError)
    return (
      <Button variant='outline' onClick={() => void links.refetch()}>
        {t('Retry')}
      </Button>
    )
  if (!linked)
    return (
      <Button variant='outline' render={<Link to='/profile' />}>
        {t('Link your GitHub account')}
      </Button>
    )

  if (relay.isPending) return <p role='status'>{t('Loading...')}</p>
  if (relay.isError)
    return (
      <div className='space-y-2'>
        <p role='status' className='text-muted-foreground'>
          {t('Unable to read your relay account.')}
        </p>
        <Button variant='outline' onClick={() => void relay.refetch()}>
          {t('Retry')}
        </Button>
      </div>
    )
  if (!relay.data)
    return (
      <Button
        variant='outline'
        render={<a href={relayAccountUrl} target='_blank' rel='noopener' />}
      >
        {t('Open the relay with the same GitHub account')}
      </Button>
    )
  if (!relay.data.handle)
    return (
      <Button
        variant='outline'
        render={<a href={relaySettingsUrl} target='_blank' rel='noopener' />}
      >
        {t('Set your relay handle')}
      </Button>
    )

  return (
    <div className='space-y-3'>
      <CopyField
        label={t('Your connection command')}
        value={`ssmcp ${relay.data.handle}@${relayOrigin.hostname}`}
      />
      <Button
        variant='ghost'
        size='sm'
        render={<a href={relaySettingsUrl} target='_blank' rel='noopener' />}
      >
        {t('Edit relay name and handle')}
      </Button>
    </div>
  )
}

export function SsmcpPage() {
  const { t } = useTranslation()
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
      <SectionPageLayout.Actions>
        <Button
          render={<a href={new URL('/account/mounts', relayOrigin).href} />}
        >
          <FolderTree aria-hidden='true' data-icon='inline-start' />
          {t('Browse mounts')}
          <ArrowUpRight aria-hidden='true' data-icon='inline-end' />
        </Button>
      </SectionPageLayout.Actions>
      <SectionPageLayout.Content>
        <div className='@container/ssmcp min-w-0 space-y-5'>
          <p className='text-muted-foreground text-sm'>
            {t('Mount your MCP resources')}
          </p>
          <div className='grid min-w-0 gap-5 @min-[54rem]/ssmcp:grid-cols-[minmax(0,1fr)_minmax(0,1fr)] @min-[54rem]/ssmcp:items-start'>
            <Card className='min-w-0'>
              <CardHeader>
                <CardTitle>
                  <h2>{t('Connect an AI client')}</h2>
                </CardTitle>
                <CardDescription>
                  {t(
                    'Add the MCP address to your client, then authorize with GitHub in your browser.'
                  )}
                </CardDescription>
              </CardHeader>
              <CardContent className='space-y-5'>
                <CopyField label={t('MCP address')} value={endpoint} />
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
                  <PublisherCommand />
                  <Button
                    variant='ghost'
                    size='sm'
                    render={<a href={new URL('/guide/', relayOrigin).href} />}
                  >
                    {t('Installation guide')}
                    <ArrowUpRight aria-hidden='true' data-icon='inline-end' />
                  </Button>
                </div>
              </CardContent>
            </Card>
          </div>
          <RelayTraffic />
        </div>
      </SectionPageLayout.Content>
    </SectionPageLayout>
  )
}
