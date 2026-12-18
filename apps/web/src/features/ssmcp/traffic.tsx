/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { isAxiosError } from 'axios'
import { RefreshCw } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { z } from 'zod'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { toIntlLocale } from '@/i18n/languages'
import { api } from '@/lib/api'
import { useAuthStore } from '@/stores/auth-store'

const trafficPath = '/api/ssmcp/traffic'
const gib = 1024 ** 3

const trafficResponse = z.object({
  success: z.literal(true),
  data: z.object({
    free_remaining_bytes: z.number().int().nonnegative(),
    paid_remaining_bytes: z.number().int().nonnegative(),
  }),
})

export function RelayTraffic({
  purchaseEnabled = true,
  compact = false,
  signInRedirect = '/ssmcp',
}: {
  purchaseEnabled?: boolean
  compact?: boolean
  signInRedirect?: string
}) {
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  const { t, i18n } = useTranslation()
  const authScope = { userId, sessionId }
  const traffic = useQuery({
    queryKey: ['ssmcp-traffic', userId, sessionId],
    enabled: !!userId,
    retry: false,
    queryFn: async ({ signal }) => {
      const response = await api.get<unknown>(trafficPath, {
        signal,
        authScope,
        skipErrorHandler: true,
        validateStatus: (status) => status === 200 || status === 404,
      })
      if (response.status === 404) return null
      return trafficResponse.parse(response.data).data
    },
  })
  // A refetch can fail after a valid response. Never show a cached balance
  // alongside a restriction or unavailable state.
  const data = traffic.isSuccess && userId ? traffic.data : null
  const regionRestricted =
    isAxiosError(traffic.error) &&
    traffic.error.response?.status === 403 &&
    traffic.error.response.headers['x-lmm-access-reason'] ===
      'region_restricted'
  const formatter = new Intl.NumberFormat(
    toIntlLocale(i18n.resolvedLanguage || i18n.language),
    {
      maximumFractionDigits: 3,
    }
  )

  const content = (
    <div
      className='flex min-w-0 flex-wrap items-center justify-between gap-5'
      aria-busy={traffic.isFetching}
    >
      {userId && traffic.isPending && <p role='status'>{t('Loading...')}</p>}
      {userId && traffic.isError && (
        <div className='flex flex-wrap items-center gap-2'>
          <p role='status'>
            {regionRestricted
              ? t('Region restricted')
              : t('Relay traffic is temporarily unavailable.')}
          </p>
          <Button
            variant='outline'
            className='min-h-11'
            disabled={traffic.isFetching}
            onClick={() => void traffic.refetch()}
          >
            {t('Retry')}
          </Button>
        </div>
      )}
      {data && (
        <dl className='flex min-w-0 flex-wrap gap-x-10 gap-y-4 wrap-anywhere'>
          <div>
            <dt className='text-muted-foreground text-sm'>
              {t('Free traffic left this month')}
            </dt>
            <dd className='mt-1 text-xl font-medium tracking-tight tabular-nums'>
              {formatter.format(data.free_remaining_bytes / gib)} GiB
            </dd>
          </div>
          <div>
            <dt className='text-muted-foreground text-sm'>
              {t('Purchased traffic left')}
            </dt>
            <dd className='mt-1 text-xl font-medium tracking-tight tabular-nums'>
              {formatter.format(data.paid_remaining_bytes / gib)} GiB
            </dd>
          </div>
        </dl>
      )}
      {userId && !traffic.isPending && !traffic.isError && !data && (
        <p className='text-muted-foreground text-sm'>{t('Not enabled')}</p>
      )}
      {(data || purchaseEnabled || !userId) && (
        <div className='flex min-w-0 flex-wrap items-center gap-2'>
          {data && (
            <Button
              variant='outline'
              size='icon'
              className='size-11'
              aria-label={t('Refresh')}
              title={t('Refresh')}
              disabled={traffic.isFetching}
              onClick={() => void traffic.refetch()}
            >
              <RefreshCw
                aria-hidden
                className={
                  traffic.isFetching ? 'motion-safe:animate-spin' : undefined
                }
              />
            </Button>
          )}
          {!userId && (
            <Button
              variant='outline'
              className='h-auto min-h-11 max-w-full whitespace-normal'
              render={
                <a
                  href={`/sign-in?redirect=${encodeURIComponent(signInRedirect)}`}
                />
              }
            >
              {t('Sign in')}
            </Button>
          )}
          {purchaseEnabled && (
            <Button
              className='h-auto min-h-11 max-w-full whitespace-normal'
              render={<a href='/store' />}
            >
              {t('Buy traffic in the store')}
            </Button>
          )}
        </div>
      )}
    </div>
  )
  if (compact) return <div className='py-3'>{content}</div>
  return (
    <Card id='traffic-settings'>
      <CardHeader>
        <CardTitle>
          <h2>{t('Relay traffic')}</h2>
        </CardTitle>
      </CardHeader>
      <CardContent>{content}</CardContent>
    </Card>
  )
}
