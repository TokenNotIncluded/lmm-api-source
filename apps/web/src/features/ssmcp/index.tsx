/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { ArrowLeft, ArrowUpRight, Copy } from 'lucide-react'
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

import { RelayTraffic } from './traffic'

const endpoint = 'https://api.lmm.best/mcp'
const projectUrl = 'https://github.com/LIghtJUNction/ssmcp'
const mountBrowserUrl = 'https://ssmcp.lmm.best/account/mounts'
const discoveryPath = '/.well-known/oauth-protected-resource/mcp'
const relayMetadata = z.object({
  resource: z.literal(endpoint),
  authorization_servers: z.array(z.string()).nonempty(),
})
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

export function SsmcpPage({
  relayOnly = false,
  signInRedirect,
}: {
  relayOnly?: boolean
  signInRedirect?: string
}) {
  const { t } = useTranslation()
  const relay = useQuery({
    queryKey: ['ssmcp-relay-discovery'],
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
      const metadata = relayMetadata.parse(await response.json())
      return metadata.authorization_servers.every(
        (issuer) => new URL(issuer).origin === new URL(endpoint).origin
      )
    },
  })
  return (
    <SectionPageLayout>
      {!relayOnly && (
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
      )}
      <SectionPageLayout.Title>
        {relayOnly ? 'SSMCP' : 'ssmcpd'}
      </SectionPageLayout.Title>
      <SectionPageLayout.Content>
        <div className='@container/ssmcp min-w-0 space-y-5'>
          <div className='flex flex-wrap items-center justify-between gap-3'>
            <p className='text-muted-foreground text-sm'>
              {t('Mount your MCP resources')}
            </p>
            <div className='flex flex-wrap items-center gap-2'>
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
              <Button
                variant='outline'
                render={
                  <a
                    href={mountBrowserUrl}
                    target='_blank'
                    rel='noopener noreferrer'
                  />
                }
              >
                {t('Browse mounts')}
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
          <RelayTraffic
            purchaseEnabled={!relayOnly}
            signInRedirect={signInRedirect}
          />
        </div>
      </SectionPageLayout.Content>
    </SectionPageLayout>
  )
}
