/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useMutation, useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { api } from '@/lib/api'
import { useAuthStore } from '@/stores/auth-store'

const trafficPath = '/api/ssmcp/traffic'
const gib = 1024 ** 3

type Traffic = {
  linked: boolean
  can_manage: boolean
  limit_packs: number | null
  sold_packs: number | null
  available_packs: number
  free_remaining_bytes: number
  paid_remaining_bytes: number
}

export function RelayTraffic() {
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  return (
    <TrafficPanel
      key={`${userId ?? ''}:${sessionId ?? ''}`}
      userId={userId}
      sessionId={sessionId}
    />
  )
}

function TrafficPanel({
  userId,
  sessionId,
}: {
  userId?: number
  sessionId?: string
}) {
  const { t, i18n } = useTranslation()
  const [operation, setOperation] = useState<string>()
  const [result, setResult] = useState<number>()
  const [limit, setLimit] = useState('')
  const authScope = { userId, sessionId }
  const traffic = useQuery({
    queryKey: ['ssmcp-traffic', userId, sessionId],
    enabled: !!userId,
    retry: false,
    queryFn: async ({ signal }) =>
      (
        await api.get<{ success: boolean; data: Traffic }>(trafficPath, {
          signal,
          authScope,
          skipErrorHandler: true,
        })
      ).data.data,
  })
  const purchase = useMutation({
    mutationFn: async (operation_key: string) =>
      (
        await api.post(
          `${trafficPath}/purchase`,
          { operation_key },
          {
            authScope,
            skipErrorHandler: true,
            validateStatus: (status) => [204, 402, 403, 409].includes(status),
          }
        )
      ).status,
    onSuccess: (status) => {
      setResult(status)
      if (status === 204) setOperation(undefined)
      void traffic.refetch()
    },
    onError: () => setResult(503),
  })
  const updateLimit = useMutation({
    mutationFn: async (limit_packs: number) =>
      api.post(`${trafficPath}/sales-limit`, { limit_packs }, { authScope }),
    onSuccess: () => {
      setLimit('')
      void traffic.refetch()
    },
  })
  const data = traffic.data
  const formatter = new Intl.NumberFormat(i18n.language, {
    maximumFractionDigits: 3,
  })

  return (
    <Card id='traffic-settings'>
      <CardHeader>
        <CardTitle>
          <h2>{t('Relay traffic')}</h2>
        </CardTitle>
        <CardDescription>
          {t('1 GiB free every month. Extra traffic costs USD 1 per GiB.')}
        </CardDescription>
      </CardHeader>
      <CardContent className='space-y-4'>
        {userId && data && (
          <Button variant='outline' render={<Link to='/wallet' />}>
            {t('Top up with available payment methods')}
          </Button>
        )}
        {!userId && (
          <Button variant='outline' render={<Link to='/sign-in' />}>
            {t('Sign in')}
          </Button>
        )}
        {userId && traffic.isError && (
          <p role='status'>{t('Relay traffic is temporarily unavailable.')}</p>
        )}
        {data && (
          <>
            {!data.linked ? (
              <Button variant='outline' render={<Link to='/profile' />}>
                {t('Link your GitHub account')}
              </Button>
            ) : (
              <div className='flex flex-wrap items-center gap-x-7 gap-y-4'>
                <dl className='flex flex-wrap gap-x-7 gap-y-2'>
                  <div>
                    <dt className='text-muted-foreground text-xs'>
                      {t('Free traffic left this month')}
                    </dt>
                    <dd className='font-mono'>
                      {formatter.format(data.free_remaining_bytes / gib)} GiB
                    </dd>
                  </div>
                  <div>
                    <dt className='text-muted-foreground text-xs'>
                      {t('Purchased traffic left')}
                    </dt>
                    <dd className='font-mono'>
                      {formatter.format(data.paid_remaining_bytes / gib)} GiB
                    </dd>
                  </div>
                </dl>
                {operation ? (
                  <div className='flex flex-wrap gap-2'>
                    <Button
                      disabled={purchase.isPending}
                      onClick={() => {
                        setResult(undefined)
                        purchase.mutate(operation)
                      }}
                    >
                      {t('Confirm USD 1 purchase')}
                    </Button>
                    <Button
                      variant='ghost'
                      disabled={purchase.isPending || result === 503}
                      onClick={() => setOperation(undefined)}
                    >
                      {t('Cancel')}
                    </Button>
                  </div>
                ) : (
                  <Button
                    disabled={!data.available_packs}
                    onClick={() => {
                      setResult(undefined)
                      setOperation(crypto.randomUUID().replaceAll('-', ''))
                    }}
                  >
                    {data.available_packs
                      ? t('Buy 1 GiB with wallet')
                      : t('Sold out')}
                  </Button>
                )}
              </div>
            )}
            {result !== undefined && (
              <p role='status' className='text-muted-foreground text-sm'>
                {result === 204
                  ? t('1 GiB added to your relay traffic.')
                  : result === 402
                    ? t('Wallet balance is too low.')
                    : result === 409
                      ? t('Sold out')
                      : result === 403
                        ? t('Link your GitHub account')
                        : t(
                            'Purchase status unavailable. Try confirming the same purchase again.'
                          )}
              </p>
            )}
            {data.can_manage && (
              <form
                className='border-border flex flex-wrap items-end gap-2 border-t pt-4'
                onSubmit={(event) => {
                  event.preventDefault()
                  if (limit !== '') updateLimit.mutate(Number(limit))
                }}
              >
                <label className='grid gap-2 text-sm'>
                  {t('Global traffic pack sales limit')}
                  <Input
                    type='number'
                    min={0}
                    max={1_000_000_000}
                    step={1}
                    placeholder={String(data.limit_packs ?? 0)}
                    value={limit}
                    onChange={(event) => setLimit(event.target.value)}
                  />
                </label>
                <Button
                  type='submit'
                  disabled={limit === '' || updateLimit.isPending}
                >
                  {t('Save')}
                </Button>
                <span className='text-muted-foreground pb-2 text-sm'>
                  {t('Packs sold: {{count}}', { count: data.sold_packs ?? 0 })}
                </span>
              </form>
            )}
          </>
        )}
      </CardContent>
    </Card>
  )
}
