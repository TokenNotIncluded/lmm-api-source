/*
Copyright (C) 2026 LIghtJUNction
*/
import { Check, ChevronDown, Copy } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from '@/components/ui/collapsible'
import { useApiBaseUrl } from '@/hooks/use-api-base-url'
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard'

function AddressCopyButton({
  address,
  label,
}: {
  address: string
  label: string
}) {
  const { t } = useTranslation()
  const { copiedText, copyToClipboard } = useCopyToClipboard({
    errorMessage: t('Failed to copy'),
  })
  return (
    <Button
      type='button'
      variant='ghost'
      size='icon'
      className='size-11'
      title={label}
      aria-label={label}
      onClick={() => void copyToClipboard(address)}
    >
      {copiedText === address ? (
        <Check className='text-success' aria-hidden='true' />
      ) : (
        <Copy aria-hidden='true' />
      )}
    </Button>
  )
}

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
  const { copyToClipboard } = useCopyToClipboard({
    errorMessage: t('Failed to copy'),
  })
  return (
    <section
      className='bg-card text-card-foreground @container/key-api min-w-0 rounded-xl px-4 py-3 sm:px-5'
      aria-label={t('API Addresses')}
    >
      <Collapsible>
        <div className='flex flex-wrap items-center justify-between gap-x-3 gap-y-1'>
          {baseUrl ? (
            <div className='flex min-w-0 flex-[1_1_18rem] items-center justify-between gap-2 @min-[36rem]/key-api:justify-start'>
              <div className='flex min-w-0 flex-col gap-0.5 @min-[36rem]/key-api:flex-row @min-[36rem]/key-api:items-baseline @min-[36rem]/key-api:gap-3'>
                <span className='text-muted-foreground shrink-0 text-xs'>
                  {t('OpenAI-compatible Base URL')}
                </span>
                <code
                  dir='ltr'
                  className='min-w-0 text-sm leading-relaxed font-medium break-all select-all'
                >
                  {baseUrl}
                </code>
              </div>
              <AddressCopyButton address={baseUrl} label={t('Copy Base URL')} />
            </div>
          ) : (
            <p className='text-muted-foreground text-sm' role='status'>
              {t(loading ? 'Loading...' : 'API address unavailable')}
            </p>
          )}
          <CollapsibleTrigger
            render={
              <Button
                type='button'
                variant='ghost'
                className='group text-muted-foreground min-h-11 px-0 text-sm @min-[36rem]/key-api:px-3'
              />
            }
          >
            {t('API Addresses')}
            <ChevronDown
              aria-hidden='true'
              className='size-4 group-aria-expanded:rotate-180 motion-safe:transition-transform'
            />
          </CollapsibleTrigger>
        </div>
        <CollapsibleContent className='space-y-3 pt-3'>
          {rootUrl && (
            <>
              <div className='grid min-w-0 gap-x-6 gap-y-3 @min-[40rem]/key-api:grid-cols-2'>
                {protocols.map(({ title, addresses }) => (
                  <div key={title} className='min-w-0 border-t pt-2'>
                    <p className='text-sm font-medium'>{title}</p>
                    {addresses.map(({ kind, path }) => {
                      const address = `${rootUrl}${path}`
                      const copyLabel = t(
                        'Copy {{protocol}} · {{addressType}}',
                        {
                          protocol: title,
                          addressType: kind,
                        }
                      )
                      return (
                        <div
                          key={path}
                          className='grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-2'
                        >
                          <div className='min-w-0'>
                            <p className='text-muted-foreground text-xs'>
                              {kind}
                            </p>
                            <code
                              dir='ltr'
                              className='text-xs leading-relaxed break-all select-all'
                            >
                              {address}
                            </code>
                          </div>
                          <AddressCopyButton
                            address={address}
                            label={copyLabel}
                          />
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
          )}
          <details className='text-muted-foreground [&[open]]:text-foreground text-xs'>
            <summary className='hover:text-foreground min-h-11 w-fit cursor-pointer py-3'>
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
                className='min-h-11'
                onClick={() => void copyToClipboard(usageCommand)}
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
                {t(
                  'Limit quota queries to 30 per minute per account. Poll once per minute. On HTTP 429, follow Retry-After if present. Quota queries require a valid key but no developer level.'
                )}
              </p>
              <p className='text-muted-foreground text-xs'>
                <code dir='ltr' className='break-all'>
                  GET /core/v1/pricing/public
                </code>{' '}
                {t('Public prices follow the site visibility settings.')}
              </p>
            </div>
          </details>
        </CollapsibleContent>
      </Collapsible>
    </section>
  )
}
