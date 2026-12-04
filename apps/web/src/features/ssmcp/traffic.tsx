/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useMutation, useQuery } from '@tanstack/react-query'
import { isAxiosError } from 'axios'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { z } from 'zod'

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

import { StoreCatalogueCard } from '../store/catalogue-product-card'
import { StoreAmount, StoreOfficialBadge } from '../store/shared'

const trafficPath = '/api/ssmcp/traffic'
const gib = 1024 ** 3
export const relayPackStoreId = 'ssmcp-relay-traffic'
export const relayPackStoreUrl = `/store/products/${relayPackStoreId}`
const relayPackDescription =
  '1 GiB free every month. Extra traffic costs USD 1 per GiB.'

export function RelayPackCatalogueCard({
  featured,
  list,
}: {
  featured: boolean
  list: boolean
}) {
  const { t } = useTranslation()
  return (
    <StoreCatalogueCard
      id={relayPackStoreId}
      title={t('SSMCP traffic pack')}
      description={t(relayPackDescription)}
      images={[]}
      price={<StoreAmount quota={500000} />}
      badges={<StoreOfficialBadge />}
      featured={featured}
      list={list}
    />
  )
}

function pendingPurchase(userId: number | undefined, key?: string | null) {
  if (!userId) return
  const storageKey = `lmm:ssmcp-purchase:${userId}`
  try {
    if (key === null) sessionStorage.removeItem(storageKey)
    else if (key) sessionStorage.setItem(storageKey, key)
    else {
      const saved = sessionStorage.getItem(storageKey)
      if (saved && /^[a-f0-9]{32}$/.test(saved)) return saved
    }
  } catch {
    // The current mount can still retry the same operation without storage.
  }
}

const trafficResponse = z.object({
  success: z.literal(true),
  data: z.object({
    linked: z.boolean(),
    can_manage: z.boolean(),
    limit_packs: z.number().int().nonnegative().nullable(),
    sold_packs: z.number().int().nonnegative().nullable(),
    available_packs: z.number().int().nonnegative(),
    free_remaining_bytes: z.number().int().nonnegative(),
    paid_remaining_bytes: z.number().int().nonnegative(),
  }),
})

export function RelayTraffic({ storefront = false }: { storefront?: boolean }) {
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  return (
    <TrafficPanel
      key={`${userId ?? ''}:${sessionId ?? ''}`}
      userId={userId}
      sessionId={sessionId}
      storefront={storefront}
    />
  )
}

function TrafficPanel({
  userId,
  sessionId,
  storefront,
}: {
  userId?: number
  sessionId?: string
  storefront: boolean
}) {
  const { t, i18n } = useTranslation()
  const [operation, setOperation] = useState(() =>
    storefront ? pendingPurchase(userId) : undefined
  )
  const [result, setResult] = useState<
    number | 'region_restricted' | undefined
  >(operation ? 503 : undefined)
  const [limit, setLimit] = useState('')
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
  const purchase = useMutation({
    mutationFn: async (operation_key: string) => {
      const response = await api.post(
        `${trafficPath}/purchase`,
        { operation_key },
        {
          authScope,
          skipErrorHandler: true,
          validateStatus: (status) => [204, 402, 403, 409].includes(status),
        }
      )
      if (
        response.status === 403 &&
        response.headers?.['x-lmm-access-reason'] === 'region_restricted'
      ) {
        return 'region_restricted' as const
      }
      return response.status
    },
    onSuccess: (status) => {
      setResult(status)
      if (status !== 'region_restricted') pendingPurchase(userId, null)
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
  const regionRestricted =
    isAxiosError(traffic.error) &&
    traffic.error.response?.status === 403 &&
    traffic.error.response.headers['x-lmm-access-reason'] ===
      'region_restricted'
  const formatter = new Intl.NumberFormat(i18n.language, {
    maximumFractionDigits: 3,
  })

  return (
    <Card id={storefront ? 'relay-traffic-pack' : 'traffic-settings'}>
      <CardHeader>
        <CardTitle className='flex flex-wrap items-center gap-2'>
          <h2>{storefront ? t('SSMCP traffic pack') : t('Relay traffic')}</h2>
          {storefront && <StoreOfficialBadge />}
        </CardTitle>
        <CardDescription>{t(relayPackDescription)}</CardDescription>
      </CardHeader>
      <CardContent className='space-y-4'>
        {!storefront && (
          <Button render={<a href={relayPackStoreUrl} />}>
            {t('Buy traffic in the store')}
          </Button>
        )}
        {storefront && data?.linked && (
          <Button variant='outline' render={<a href='/wallet' />}>
            {t('Top up with available payment methods')}
          </Button>
        )}
        {!userId && (
          <Button
            variant='outline'
            render={
              <a
                href={`/sign-in?redirect=${encodeURIComponent(
                  storefront ? relayPackStoreUrl : '/ssmcp'
                )}`}
              />
            }
          >
            {t('Sign in')}
          </Button>
        )}
        {userId && traffic.isPending && <p role='status'>{t('Loading...')}</p>}
        {data === null && !traffic.isError && (
          <p role='status'>{t('Relay traffic sales are not open yet.')}</p>
        )}
        {userId && traffic.isError && (
          <div className='flex flex-wrap items-center gap-2'>
            <p role='status'>
              {regionRestricted
                ? t('Region restricted')
                : t('Relay traffic is temporarily unavailable.')}
            </p>
            <Button
              variant='outline'
              size='sm'
              onClick={() => void traffic.refetch()}
            >
              {t('Retry')}
            </Button>
          </div>
        )}
        {data && (
          <>
            {!data.linked ? (
              <Button variant='outline' render={<a href='/profile' />}>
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
                {storefront &&
                  (operation ? (
                    <div className='flex flex-wrap gap-2'>
                      <Button
                        disabled={purchase.isPending}
                        onClick={() => {
                          pendingPurchase(userId, operation)
                          setResult(undefined)
                          purchase.mutate(operation)
                        }}
                      >
                        {t('Confirm USD 1 purchase')}
                      </Button>
                      <Button
                        variant='ghost'
                        disabled={
                          purchase.isPending ||
                          result === 503 ||
                          result === 'region_restricted'
                        }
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
                  ))}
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
                        : result === 'region_restricted'
                          ? t('Region restricted')
                          : t(
                              'Purchase status unavailable. Try confirming the same purchase again.'
                            )}
              </p>
            )}
            {!storefront && data.can_manage && (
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
