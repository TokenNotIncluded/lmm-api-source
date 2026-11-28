/*
Copyright (C) 2026 LIghtJUNction
*/
import { Copy } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Button } from '@/components/ui/button'
import { useApiBaseUrl } from '@/hooks/use-api-base-url'
import { copyToClipboard } from '@/lib/copy-to-clipboard'

export function ApiBaseUrl() {
  const { t } = useTranslation()
  const { baseUrl, rootUrl, loading } = useApiBaseUrl()
  const protocols = [
    {
      title: t('OpenAI Chat Completions'),
      addresses: [
        { kind: t('Base URL'), path: '/v1' },
        { kind: t('Endpoint'), path: '/v1/chat/completions' },
      ],
    },
    {
      title: t('OpenAI Responses'),
      addresses: [
        { kind: t('Base URL'), path: '/v1' },
        { kind: t('Endpoint'), path: '/v1/responses' },
      ],
    },
    {
      title: t('Anthropic Messages'),
      addresses: [
        { kind: t('Base URL'), path: '' },
        { kind: t('Endpoint'), path: '/v1/messages' },
      ],
    },
    {
      title: t('Gemini'),
      addresses: [
        { kind: t('REST base URL'), path: '/v1beta' },
        {
          kind: t('Endpoint'),
          path: '/v1beta/models/MODEL_ID:generateContent',
        },
        {
          kind: t('Streaming endpoint'),
          path: '/v1beta/models/MODEL_ID:streamGenerateContent?alt=sse',
        },
      ],
    },
  ]
  const usageCommand = baseUrl
    ? `curl '${baseUrl.replaceAll("'", "'\\''")}/usage' \\\n  -H 'Authorization: Bearer API_KEY'`
    : ''
  return (
    <section
      className='bg-muted/35 @container/key-api mb-6 min-w-0 space-y-3 rounded-xl px-4 py-3 sm:px-5'
      aria-label={t('API Addresses')}
    >
      <p className='text-sm font-medium'>{t('API Addresses')}</p>
      {rootUrl ? (
        <>
          <div className='grid min-w-0 gap-x-6 gap-y-3 @min-[40rem]/key-api:grid-cols-2'>
            {protocols.map(({ title, addresses }) => (
              <div key={title} className='min-w-0 border-t pt-2'>
                <p className='text-sm font-medium'>{title}</p>
                {addresses.map(({ kind, path }) => {
                  const address = `${rootUrl}${path}`
                  const copyLabel = t('Copy {{protocol}} · {{addressType}}', {
                    protocol: title,
                    addressType: kind,
                  })
                  return (
                    <div
                      key={path}
                      className='grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-2'
                    >
                      <div className='min-w-0'>
                        <p className='text-muted-foreground text-xs'>{kind}</p>
                        <code className='text-xs break-all'>{address}</code>
                      </div>
                      <Button
                        type='button'
                        variant='ghost'
                        size='icon'
                        className='min-h-11 min-w-11'
                        aria-label={copyLabel}
                        title={copyLabel}
                        onClick={async () => {
                          if (await copyToClipboard(address)) {
                            toast.success(t('Copied to clipboard'))
                          } else toast.error(t('Failed to copy'))
                        }}
                      >
                        <Copy aria-hidden='true' />
                      </Button>
                    </div>
                  )
                })}
              </div>
            ))}
          </div>
          <p className='text-muted-foreground text-xs'>
            {t(
              'Use the base URL for client settings. Replace MODEL_ID with your model ID in Gemini endpoints.'
            )}
          </p>
        </>
      ) : (
        <p className='text-muted-foreground text-sm' role='status'>
          {t(loading ? 'Loading...' : 'API address unavailable')}
        </p>
      )}
      <details className='text-muted-foreground [&[open]]:text-foreground text-xs'>
        <summary className='hover:text-foreground w-fit cursor-pointer py-2'>
          {t('Query API key quota (read-only)')}
        </summary>
        <div className='space-y-2'>
          <p>
            {t(
              'GET /v1/usage reports this API key only (scope=token, currency=USD), not your account balance or subscription.'
            )}
          </p>
          <pre className='bg-muted overflow-x-auto rounded p-2 text-xs break-all whitespace-pre-wrap'>
            {usageCommand}
          </pre>
          <Button
            type='button'
            variant='outline'
            disabled={!baseUrl}
            onClick={async () => {
              if (await copyToClipboard(usageCommand)) {
                toast.success(t('Copied to clipboard'))
              } else toast.error(t('Failed to copy'))
            }}
          >
            {t('Copy quota query')}
          </Button>
          <p className='text-muted-foreground text-xs'>
            {t(
              'Replace API_KEY locally with your key. This example never includes your real key.'
            )}
          </p>
          <p className='text-muted-foreground text-xs'>
            {t(
              'Response fields: valid, currency, remaining, used_today, used_total, total_quota, unlimited, updated_at. With unlimited=true, remaining and total_quota are null. used_today uses retained UTC logs; it is null when logging is disabled and may be incomplete after log deletion or interruptions.'
            )}
          </p>
          <p className='text-muted-foreground text-xs'>
            {t('Model prices remain available at GET /v1/pricing.')}
          </p>
          <p className='text-muted-foreground text-xs'>
            {t(
              'Limit: 30 queries per minute per account. Poll once per minute; on HTTP 429, respect Retry-After. Quota queries require a valid key but no developer level; pricing uses normal relay authentication.'
            )}
          </p>
        </div>
      </details>
    </section>
  )
}
