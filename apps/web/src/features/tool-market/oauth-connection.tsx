import { Copy, Terminal } from 'lucide-react'
/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useState } from 'react'

import { Button } from '@/components/ui/button'

import { marketOAuthCommand } from './oauth-command'
import { useMarketTranslation as useTranslation } from './provider-i18n'

export function MarketOAuthConnection({ endpoint }: { endpoint: string }) {
  const { t } = useTranslation()
  const [status, setStatus] = useState<{
    value: string
    failed: boolean
  } | null>(null)
  // The parent supplies a validated, query-free server path.
  const target = endpoint
  const command = marketOAuthCommand(target)
  const copy = async (value: string) => {
    try {
      await navigator.clipboard.writeText(value)
      setStatus({ value, failed: false })
    } catch {
      setStatus({ value, failed: true })
    }
  }
  const visibleStatus =
    status && [target, command].includes(status.value) ? status : null
  return (
    <div className='min-w-0 space-y-4'>
      <h4 className='text-sm font-semibold'>{t('OAuth browser login')}</h4>
      <p className='text-muted-foreground text-sm leading-6'>
        {t(
          'Add this server URL in an MCP client, choose OAuth, and approve access in your browser. No pasted token is needed.'
        )}
      </p>
      <div className='min-w-0 space-y-2'>
        <code
          className='bg-muted block overflow-x-auto rounded-lg p-3 text-sm whitespace-nowrap'
          tabIndex={0}
        >
          {target}
        </code>
        <Button className='min-h-11 shrink-0' onClick={() => void copy(target)}>
          <Copy aria-hidden='true' />
          {t('Copy server URL')}
        </Button>
      </div>
      <details className='border-t pt-2'>
        <summary className='focus-visible:ring-ring flex min-h-11 cursor-pointer items-center gap-2 rounded-md text-sm font-medium focus-visible:ring-2'>
          <Terminal aria-hidden='true' className='size-4' />
          {t('Set up in Codex')}
        </summary>
        <div className='space-y-3 pb-2'>
          <pre
            className='bg-muted max-w-full overflow-x-auto rounded-lg p-4 text-xs leading-6'
            tabIndex={0}
          >
            {command}
          </pre>
          <Button
            variant='outline'
            className='min-h-11'
            onClick={() => void copy(command)}
          >
            {t('Copy command')}
          </Button>
        </div>
      </details>
      {visibleStatus && (
        <p role={visibleStatus.failed ? 'alert' : 'status'}>
          {t(visibleStatus.failed ? 'Copy failed' : 'Copied')}
        </p>
      )}
      <p className='text-muted-foreground text-sm leading-5'>
        {t(
          'After login, select this OAuth client and set tool access and spending limits. Login alone does not authorize spending.'
        )}
      </p>
    </div>
  )
}
