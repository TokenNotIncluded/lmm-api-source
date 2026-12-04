/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { Link } from '@tanstack/react-router'
import { ArrowUpRight, Braces, Copy, FolderTree, Radio } from 'lucide-react'
import { useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'

import { RelayTraffic } from './traffic'

const relayOrigin = 'https://ssmcp.lmm.best'
const endpoint = `${relayOrigin}/mcp`

function CopyField({ label, value }: { label: string; value: string }) {
  const { t } = useTranslation()
  const id = useId()
  const field = useRef<HTMLInputElement>(null)
  const [copied, setCopied] = useState(false)

  async function copy() {
    try {
      await navigator.clipboard.writeText(value)
      setCopied(true)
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
      <div className='bg-muted/50 ring-border flex min-w-0 items-center gap-2 rounded-xl p-1.5 ring-1'>
        <input
          ref={field}
          id={id}
          value={value}
          readOnly
          onFocus={(event) => event.currentTarget.select()}
          spellCheck={false}
          className='focus-visible:outline-ring h-8 min-w-0 flex-1 rounded-md bg-transparent px-2 font-mono text-sm focus-visible:outline-2'
        />
        <Button
          variant='ghost'
          size='sm'
          aria-label={t('Copy {{label}}', { label })}
          onClick={() => void copy()}
        >
          <Copy aria-hidden='true' />
          {copied ? t('Copied') : t('Copy')}
        </Button>
      </div>
      <span className='sr-only' role='status'>
        {copied ? t('Copied') : ''}
      </span>
    </div>
  )
}

export function SsmcpPage() {
  const { t } = useTranslation()
  return (
    <main className='mx-auto grid min-h-[75vh] w-full max-w-6xl content-start gap-12 px-5 py-12 sm:px-8 sm:py-20'>
      <header className='border-border grid gap-7 border-b pb-10 md:grid-cols-[1fr_auto] md:items-end'>
        <div className='space-y-4'>
          <Link
            to='/'
            className='text-muted-foreground hover:text-foreground text-sm font-medium tracking-wide'
          >
            LMM API
          </Link>
          <h1 className='text-6xl font-semibold tracking-tighter sm:text-7xl'>
            ssmcpd
          </h1>
          <p className='text-muted-foreground max-w-lg text-xl'>
            {t('Mount your MCP resources')}
          </p>
        </div>
        <Button size='lg' render={<a href={`${relayOrigin}/account/mounts`} />}>
          <FolderTree aria-hidden='true' data-icon='inline-start' />
          {t('Browse mounts')}
          <ArrowUpRight aria-hidden='true' data-icon='inline-end' />
        </Button>
      </header>
      <div className='grid gap-6 md:grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)]'>
        <section className='bg-card min-w-0 space-y-6 rounded-2xl border p-6 sm:p-8'>
          <div className='space-y-3'>
            <Braces className='text-primary size-6' aria-hidden='true' />
            <h2 className='text-2xl font-semibold tracking-tight'>
              {t('Connect an AI client')}
            </h2>
            <p className='text-muted-foreground text-sm leading-relaxed'>
              {t(
                'Add the MCP address to your client, then authorize with GitHub in your browser.'
              )}
            </p>
          </div>
          <CopyField label={t('MCP address')} value={endpoint} />
          <details className='border-border space-y-4 border-t pt-4'>
            <summary className='cursor-pointer text-sm font-medium'>
              {t('Set up Codex')}
            </summary>
            <CopyField
              label={t('Add the server')}
              value={`codex mcp add ssmcpd --url ${endpoint}`}
            />
            <CopyField
              label={t('Authorize with OAuth')}
              value='codex mcp login ssmcpd'
            />
          </details>
        </section>
        <section className='bg-muted/30 space-y-5 rounded-2xl border p-6 sm:p-8'>
          <Radio className='text-primary size-6' aria-hidden='true' />
          <h2 className='text-2xl font-semibold tracking-tight'>
            {t('Publish MCP resources')}
          </h2>
          <p className='text-muted-foreground text-sm leading-relaxed'>
            {t(
              'Run ssmcp on your computer or server to mount your own MCP services.'
            )}
          </p>
          <Button
            variant='outline'
            render={<a href={`${relayOrigin}/guide/`} />}
          >
            {t('Installation guide')}
            <ArrowUpRight aria-hidden='true' data-icon='inline-end' />
          </Button>
        </section>
      </div>
      <RelayTraffic />
    </main>
  )
}
