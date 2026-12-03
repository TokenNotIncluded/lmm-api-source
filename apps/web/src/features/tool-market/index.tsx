/*
Copyright (C) 2026 LIghtJUNction
SPDX-License-Identifier: AGPL-3.0-or-later
*/
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import {
  PackageSearch,
  PackageX,
  Plug,
  Search,
  Store,
  XCircle,
} from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { ConfirmDialog } from '@/components/confirm-dialog'
import { SectionPageLayout } from '@/components/layout/components/section-page-layout'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from '@/components/ui/empty'
import { Field, FieldGroup, FieldLabel } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Separator } from '@/components/ui/separator'
import { Skeleton } from '@/components/ui/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Textarea } from '@/components/ui/textarea'
import { MarketAIReviewHistory } from '@/features/market-ai-review/history'
import { useWalletCurrency } from '@/hooks/use-wallet-currency'
import { useAuthStore } from '@/stores/auth-store'

import {
  marketAPI,
  marketSupports,
  MarketAPIError,
  type CallResponse,
  type Grant,
  type Installation,
  type MarketService,
  type MarketSummary,
  type MarketTool,
  type MarketToken,
  type MarketDetail,
  type MarketOAuthClient,
} from './api'
import { marketErrorKey } from './call-utils'
import { MarketCatalogGrid } from './catalog-grid'
import { MarketConnections } from './connections'
import { marketStatus, marketPermissionList } from './copy'
import { MarketMetaToolCard } from './meta-tool-card'
import { useMarketTranslation as useTranslation } from './provider-i18n'
import { ProviderOAuthConnections } from './provider-oauth-connections'
import { MarketRecords } from './records-panel'
import {
  remoteOAuthRedirectURI,
  readRemoteOAuthCallback,
  clearRemoteOAuthFragment,
} from './remote-server-api'
import { RemoteServers } from './remote-servers'
import { MarketReviewQueue } from './review-queue'
import { ServiceEditor } from './service-editor'
import { parseMarketServiceID } from './service-link'
import { MarketNextStep, MarketUsageGuide } from './setup-guide'
import { MarketStatusIcon } from './status-icon'
import { CallDialog, GrantDialog } from './tool-actions'
import { usagePriceLabel } from './usage-pricing'

export function ToolMarket({
  initialServiceID,
  initialTab = 'market',
}: {
  initialServiceID?: string
  initialTab?: 'market' | 'connections' | 'mine'
}) {
  const userID = useAuthStore((state) => state.auth.user?.id)
  return (
    <ToolMarketWorkspace
      key={userID ?? 'signed-out'}
      initialServiceID={initialServiceID}
      initialTab={initialTab}
    />
  )
}

// Discard drafts, provider secrets, arguments and results when the signed-in
// account changes, even if the router preserves the market page component.
function ToolMarketWorkspace({
  initialServiceID,
  initialTab,
}: {
  initialServiceID?: string
  initialTab: 'market' | 'connections' | 'mine'
}) {
  const { t } = useTranslation()
  const user = useAuthStore((state) => state.auth.user)
  const cache = useQueryClient()
  const key = ['tool-market', user?.id]
  const [tab, setTab] = useState<string>(
    initialServiceID ? 'market' : initialTab
  )
  const [providerCallback, setProviderCallback] = useState(
    readRemoteOAuthCallback
  )
  const [connectionPage, setConnectionPage] = useState(
    providerCallback ? 'servers' : 'clients'
  )
  const clearProviderCallback = useCallback(() => setProviderCallback(null), [])
  useEffect(() => {
    if (providerCallback) clearRemoteOAuthFragment()
  }, [providerCallback])
  const [searchInput, setSearchInput] = useState('')
  const [search, setSearch] = useState('')
  const [offset, setOffset] = useState(0)
  const [executionType, setExecutionType] = useState('')
  const [callsOffset, setCallsOffset] = useState(0)
  const [incomeOffset, setIncomeOffset] = useState(0)
  const [selected, setSelected] = useState<{
    id: string
    mode: 'published' | 'draft' | 'review'
  } | null>(null)
  const [editor, setEditor] = useState(false)
  const [editorInitial, setEditorInitial] = useState<MarketDetail>()
  const [client, setClient] = useState('web-market')
  const [grantTool, setGrantTool] = useState<MarketTool | null>(null)
  const [callTool, setCallTool] = useState<{
    tool: MarketTool
    grant: Grant
    endpoint: string
  } | null>(null)
  const [reviewNote, setReviewNote] = useState('')
  const [record, setRecord] = useState<CallResponse | null>(null)
  const [deleteTarget, setDeleteTarget] = useState<MarketService | null>(null)
  useEffect(() => {
    const id = parseMarketServiceID(initialServiceID)
    setTab(id ? 'market' : initialTab)
    setSelected(id ? { id, mode: 'published' } : null)
    setEditor(false)
    setGrantTool(null)
    setCallTool(null)
    setRecord(null)
  }, [initialServiceID, initialTab])
  const deletion = useMutation({
    retry: false,
    mutationFn: marketAPI.deleteService,
    onSuccess: async (_, id) => {
      const retiredDetail = { queryKey: [...key, 'detail', id] }
      await cache.cancelQueries(retiredDetail)
      cache.removeQueries(retiredDetail)
      setSelected((value) => (value?.id === id ? null : value))
      setDeleteTarget(null)
      void cache.invalidateQueries({
        queryKey: ['tool-market'],
        predicate: (query) =>
          !(query.queryKey[2] === 'detail' && query.queryKey[3] === id),
      })
    },
  })
  const requestDelete = (service: MarketService) => {
    if (!marketSupports(config.data, 'service_deletion')) return
    deletion.reset()
    setDeleteTarget(service)
  }
  const review = useMutation({
    retry: false,
    mutationFn: async (input: {
      serviceID: string
      versionID: string
      approve: boolean
      note: string
    }) => {
      // Stop an older detail request before publishing removes the draft.
      await cache.cancelQueries({
        queryKey: [...key, 'detail', input.serviceID],
        predicate: (query) => query.queryKey[4] !== 'published',
      })
      return marketAPI.review(
        input.serviceID,
        input.versionID,
        input.approve,
        input.note
      )
    },
    onSuccess: async (_, input) => {
      const retiredDetail = {
        queryKey: [...key, 'detail', input.serviceID],
        predicate: (query: { queryKey: readonly unknown[] }) =>
          query.queryKey[4] !== 'published',
      }
      await cache.cancelQueries(retiredDetail)
      cache.removeQueries(retiredDetail)
      setSelected((current) =>
        current?.id === input.serviceID && current.mode !== 'published'
          ? null
          : current
      )
      // React may not have committed the selection change yet. Never refetch
      // the consumed draft through the still-mounted detail observer.
      void cache.invalidateQueries({
        queryKey: ['tool-market'],
        predicate: (query) =>
          !(
            query.queryKey[1] === user?.id &&
            query.queryKey[2] === 'detail' &&
            query.queryKey[3] === input.serviceID &&
            query.queryKey[4] !== 'published'
          ),
      })
    },
  })
  const config = useQuery({
    queryKey: [...key, 'config'],
    queryFn: marketAPI.config,
  })
  const serviceDeletionSupported = marketSupports(
    config.data,
    'service_deletion'
  )
  const catalog = useQuery({
    queryKey: [...key, 'catalog', search, offset, executionType],
    queryFn: () => marketAPI.list(search, offset, executionType),
    enabled: tab === 'market',
  })
  const mine = useQuery({
    queryKey: [...key, 'services'],
    queryFn: () => marketAPI.mine<MarketService>('services'),
    enabled: tab === 'mine',
  })
  const favorites = useQuery({
    queryKey: [...key, 'favorites'],
    queryFn: () => marketAPI.mine<MarketSummary>('favorites'),
    enabled: tab === 'market',
  })
  const installs = useQuery({
    queryKey: [...key, 'installations'],
    queryFn: () => marketAPI.mine<Installation>('installations'),
  })
  const grants = useQuery({
    queryKey: [...key, 'grants'],
    queryFn: () => marketAPI.mine<Grant>('grants'),
  })
  const tokens = useQuery({
    queryKey: [...key, 'tokens'],
    queryFn: () => marketAPI.mine<MarketToken>('tokens'),
  })
  const oauthEnabled = marketSupports(config.data, 'mcp_oauth')
  const oauthClients = useQuery({
    queryKey: [...key, 'oauth-clients'],
    queryFn: () => marketAPI.mine<MarketOAuthClient>('oauth-clients'),
    enabled: oauthEnabled,
  })
  const eligibleOAuthIDs =
    oauthEnabled && oauthClients.data
      ? oauthClients.data.map((row) => row.client_id)
      : []
  useEffect(() => {
    if (
      client.startsWith('oauth:') &&
      ((config.isSuccess && !oauthEnabled) ||
        (oauthClients.isSuccess &&
          !oauthClients.data.some((row) => row.client_id === client)))
    ) {
      setClient('web-market')
      setGrantTool(null)
    }
  }, [
    client,
    config.isSuccess,
    oauthEnabled,
    oauthClients.isSuccess,
    oauthClients.data,
  ])
  const detail = useQuery({
    queryKey: [...key, 'detail', selected?.id, selected?.mode],
    queryFn: ({ signal }) => {
      if (!selected) throw new Error('Missing service')
      return marketAPI.detail(selected.id, selected.mode, signal)
    },
    enabled: !!selected && !editor && !review.isPending && !deletion.isPending,
  })
  const calls = useQuery({
    queryKey: [...key, 'calls', callsOffset],
    queryFn: () => marketAPI.calls(callsOffset),
    enabled: tab === 'records',
  })
  const income = useQuery({
    queryKey: [...key, 'income', incomeOffset],
    queryFn: () => marketAPI.income(incomeOffset),
    enabled: tab === 'records',
  })
  const reviews = useQuery({
    queryKey: [...key, 'reviews'],
    queryFn: marketAPI.reviews,
    enabled: tab === 'review' && (user?.role ?? 0) >= 10,
  })
  const action = useMutation({
    retry: false,
    mutationFn: (operation: () => Promise<unknown>) => operation(),
    onSuccess: () => {
      void cache.invalidateQueries({ queryKey: ['tool-market'] })
    },
  })
  const { formatQuota: formatRawQuota } = useWalletCurrency()
  const formatQuota = (quota: number) =>
    formatRawQuota(quota, { digitsLarge: 8, digitsSmall: 8 })
  const chooseTab = (value: string) => {
    setTab(value)
    setSelected(null)
    setEditor(false)
    action.reset()
    review.reset()
  }
  const current = detail.data
  const clients = [
    ...new Set([
      'web-market',
      ...[
        client,
        ...(tokens.data ?? []).map((row) => row.client_id),
        ...(installs.data ?? []).map((row) => row.client_id),
        ...(grants.data ?? []).map((row) => row.client_id),
      ].filter((id) => !id.startsWith('oauth:')),
      ...eligibleOAuthIDs,
    ]),
  ]
  const accessReady =
    installs.isSuccess &&
    grants.isSuccess &&
    (!client.startsWith('oauth:') ||
      (oauthClients.isSuccess && eligibleOAuthIDs.includes(client)))
  const openPublisher = () => {
    setSelected(null)
    setEditorInitial(undefined)
    setEditor(true)
  }
  const editDraft = async () => {
    if (!current || !selected) return
    let source = current
    if (selected.mode === 'published') {
      try {
        source = await marketAPI.detail(current.service.id, 'draft')
      } catch (error) {
        if (
          !(error instanceof MarketAPIError) ||
          error.code !== 'TOOL_MARKET_NOT_FOUND'
        ) {
          throw error
        }
      }
    }
    if (source.version.status === 'pending') {
      setSelected({ id: source.service.id, mode: 'draft' })
      return
    }
    setEditorInitial(source)
    setEditor(true)
  }
  const chooseClient = (id: string) => {
    setClient(id)
    setSearch('')
    setSearchInput('')
    setOffset(0)
    setExecutionType('')
    chooseTab('market')
  }
  const browse = (items: MarketSummary[]) => (
    <MarketCatalogGrid
      items={items}
      formatQuota={formatQuota}
      onSelect={(id) => setSelected({ id, mode: 'published' })}
    />
  )
  return (
    <SectionPageLayout>
      <SectionPageLayout.Title>{t('Tool market')}</SectionPageLayout.Title>
      <SectionPageLayout.Actions>
        <Button
          variant={tab === 'connections' ? 'outline' : 'default'}
          className='min-h-11'
          onClick={() => chooseTab('connections')}
        >
          <Plug aria-hidden='true' />
          {t('Connect MCP')}
        </Button>
        <Button variant='outline' className='min-h-11' onClick={openPublisher}>
          {t('Publish a tool')}
        </Button>
      </SectionPageLayout.Actions>
      <SectionPageLayout.Content>
        <ConfirmDialog
          open={deleteTarget !== null}
          onOpenChange={(open) => {
            if (!open && !deletion.isPending) setDeleteTarget(null)
          }}
          title={t('Delete this tool service?')}
          desc={t(
            'The service will disappear from the market and your services, and new calls will stop. Running calls can finish. Call, payment, and review history is kept.'
          )}
          confirmText={t('Delete')}
          destructive
          isLoading={deletion.isPending}
          handleConfirm={() => {
            if (serviceDeletionSupported && deleteTarget) {
              deletion.mutate(deleteTarget.id)
            }
          }}
        >
          {deletion.isError && (
            <p role='alert' className='text-destructive text-sm'>
              {t('Could not delete this service. Retry.')}
            </p>
          )}
        </ConfirmDialog>
        <div className='w-full max-w-6xl space-y-5'>
          {config.isError && (
            <Alert variant='destructive'>
              <AlertTitle>{t('Could not load market settings')}</AlertTitle>
              <AlertDescription>
                <Button variant='outline' onClick={() => void config.refetch()}>
                  {t('Retry')}
                </Button>
              </AlertDescription>
            </Alert>
          )}
          {config.data && !config.data.enabled && tab !== 'connections' && (
            <Alert className='flex flex-wrap items-center justify-between gap-3 px-4 py-3'>
              <AlertTitle>{t('Remote tool calls are paused.')}</AlertTitle>
              {(user?.role ?? 0) >= 100 && (
                <Button variant='outline' onClick={() => chooseTab('review')}>
                  {t('Configure market')}
                </Button>
              )}
            </Alert>
          )}
          {editor ? (
            <ServiceEditor
              key={selected?.id ?? 'new'}
              initial={editorInitial}
              feeBps={config.data?.fee_bps}
              onCancel={() => setEditor(false)}
              onSaved={(id) => {
                setEditor(false)
                setTab('mine')
                setSelected({ id, mode: 'draft' })
              }}
            />
          ) : (
            <Tabs
              value={tab}
              onValueChange={(value) => chooseTab(String(value))}
            >
              <div className='min-w-0'>
                <TabsList variant='navigation' aria-label={t('Tool market')}>
                  <TabsTrigger value='market'>{t('Discover')}</TabsTrigger>
                  <TabsTrigger value='connections'>
                    {t('Connections and limits')}
                  </TabsTrigger>
                  <TabsTrigger value='mine'>{t('My publications')}</TabsTrigger>
                  <TabsTrigger value='records'>{t('Call records')}</TabsTrigger>
                  {(user?.role ?? 0) >= 10 && (
                    <TabsTrigger value='review'>
                      {t('Review queue')}
                    </TabsTrigger>
                  )}
                </TabsList>
              </div>
              {selected ? (
                <section className='space-y-5 pt-4'>
                  <Button variant='ghost' onClick={() => setSelected(null)}>
                    {t('Back to list')}
                  </Button>
                  {detail.isPending && <p role='status'>{t('Loading…')}</p>}
                  {detail.isError && (
                    <p role='alert' className='text-destructive'>
                      {t(
                        'This service is unavailable or you do not have access.'
                      )}{' '}
                      <Button
                        variant='outline'
                        onClick={() => void detail.refetch()}
                      >
                        {t('Retry')}
                      </Button>
                    </p>
                  )}
                  {current && (
                    <>
                      <div className='flex flex-wrap items-start justify-between gap-4'>
                        <div className='min-w-0 flex-1 basis-64 space-y-2'>
                          <h3 className='text-xl font-semibold break-words'>
                            {current.version.name}
                          </h3>
                          <p className='text-muted-foreground max-w-[70ch] text-sm leading-6 break-words whitespace-pre-wrap'>
                            {current.version.description}
                          </p>
                          <p className='text-muted-foreground text-xs'>
                            {current.version.execution_type === 'builtin'
                              ? t('Platform builtin')
                              : t('Provider account {{id}}', {
                                  id: current.service.owner_id,
                                })}
                          </p>
                        </div>
                        <Badge variant='secondary'>
                          <MarketStatusIcon value={current.version.status} />
                          {marketStatus(current.version.status, t)}
                        </Badge>
                      </div>
                      {((tab === 'mine' &&
                        current.service.owner_id === user?.id) ||
                        (tab === 'review' && (user?.role ?? 0) >= 10)) && (
                        <MarketAIReviewHistory
                          source='tool'
                          id={current.service.id}
                          versionId={current.version.id}
                          onApplied={(approved) => {
                            void cache.invalidateQueries({
                              queryKey: [...key, 'services'],
                            })
                            void cache.invalidateQueries({
                              queryKey: [...key, 'reviews'],
                            })
                            if (approved && selected.mode === 'draft') {
                              const retired = {
                                queryKey: [
                                  ...key,
                                  'detail',
                                  current.service.id,
                                ],
                                predicate: (query: {
                                  queryKey: readonly unknown[]
                                }) => query.queryKey[4] !== 'published',
                              }
                              void cache.cancelQueries(retired).then(() => {
                                cache.removeQueries(retired)
                                setSelected((value) =>
                                  value?.id === current.service.id
                                    ? { id: value.id, mode: 'published' }
                                    : value
                                )
                              })
                            } else if (
                              !approved ||
                              selected.mode === 'review'
                            ) {
                              void cache.invalidateQueries({
                                queryKey: [
                                  ...key,
                                  'detail',
                                  current.service.id,
                                ],
                              })
                            }
                          }}
                        />
                      )}
                      <dl className='bg-muted/40 grid gap-4 rounded-lg p-4 text-sm sm:grid-cols-2'>
                        <div>
                          <dt className='text-muted-foreground'>
                            {t('Data recipient')}
                          </dt>
                          <dd className='break-all'>
                            {current.version.endpoint ||
                              t('Runs on this platform')}
                          </dd>
                        </div>
                        <div>
                          <dt className='text-muted-foreground'>
                            {t('Version')}
                          </dt>
                          <dd className='font-mono text-xs break-all'>
                            {current.version.id}
                          </dd>
                        </div>
                      </dl>
                      {current.version.execution_type === 'builtin' && (
                        <Alert>
                          <AlertTitle>{t('Free tool calls')}</AlertTitle>
                          <AlertDescription>
                            {t(
                              'Platform tools do not charge a tool fee. Model generation and transfers still use their normal pricing and require confirmation.'
                            )}
                          </AlertDescription>
                        </Alert>
                      )}
                      {selected.mode === 'published' ? (
                        <>
                          <Field className='max-w-md'>
                            <FieldLabel htmlFor='market-active-client'>
                              {t('Client ID')}
                            </FieldLabel>
                            <select
                              id='market-active-client'
                              value={client}
                              className='border-input bg-background focus-visible:ring-ring min-h-11 w-full rounded-md border px-3 text-base outline-none focus-visible:ring-2 sm:text-sm'
                              onChange={(e) => setClient(e.target.value)}
                            >
                              {clients.map((id) => (
                                <option key={id} value={id}>
                                  {id === 'web-market' ? t('This browser') : id}
                                </option>
                              ))}
                            </select>
                            <p className='text-muted-foreground text-xs'>
                              {t(
                                'Choose this browser to try a tool, or a connected client to give it access.'
                              )}
                            </p>
                          </Field>
                          <Button
                            variant='outline'
                            onClick={() => chooseTab('connections')}
                          >
                            {t('Connect another client')}
                          </Button>
                          <Button
                            variant='outline'
                            disabled={action.isPending}
                            onClick={() =>
                              action.mutate(() =>
                                marketAPI.favorite(
                                  current.service.id,
                                  !favorites.data?.some(
                                    (item) => item.id === current.service.id
                                  )
                                )
                              )
                            }
                          >
                            {favorites.data?.some(
                              (item) => item.id === current.service.id
                            )
                              ? t('Remove favorite')
                              : t('Favorite')}
                          </Button>
                          {current.service.owner_id === user?.id &&
                            current.version.execution_type !== 'builtin' && (
                              <Button
                                variant='outline'
                                disabled={action.isPending}
                                onClick={() => action.mutate(editDraft)}
                              >
                                {t('Edit draft')}
                              </Button>
                            )}
                          {serviceDeletionSupported &&
                            (current.service.owner_id === user?.id ||
                              (user?.role ?? 0) >= 10) &&
                            current.version.execution_type !== 'builtin' && (
                              <Button
                                variant='outline'
                                disabled={deletion.isPending}
                                onClick={() => requestDelete(current.service)}
                              >
                                {t('Delete')}
                              </Button>
                            )}
                        </>
                      ) : (
                        <div className='space-y-3'>
                          {selected.mode === 'draft' && (
                            <MarketNextStep>
                              {current.version.status === 'pending'
                                ? t(
                                    'Submitted for review. Wait for the review result before editing this version.'
                                  )
                                : t(
                                    'Submitting checks the connection and tool definitions before sending the draft for review.'
                                  )}
                            </MarketNextStep>
                          )}
                          <p className='text-sm'>
                            {current.validated
                              ? t(
                                  'Connection and definitions checked. This is not a guarantee of tool safety.'
                                )
                              : t(
                                  'Validate the connection and definitions before review.'
                                )}
                          </p>
                          {current.version.review_note && (
                            <p className='text-sm'>
                              {current.version.review_note}
                            </p>
                          )}
                          {selected.mode === 'draft' ? (
                            <div className='flex flex-wrap gap-2'>
                              <Button
                                variant='outline'
                                disabled={
                                  action.isPending ||
                                  current.version.status === 'pending'
                                }
                                onClick={() => action.mutate(editDraft)}
                              >
                                {t('Edit draft')}
                              </Button>
                              <Button
                                variant='outline'
                                disabled={
                                  action.isPending ||
                                  current.version.status === 'pending'
                                }
                                onClick={() =>
                                  action.mutate(() =>
                                    marketAPI.validate(current.service.id)
                                  )
                                }
                              >
                                {t('Validate connection')}
                              </Button>
                              <Button
                                disabled={
                                  action.isPending ||
                                  current.version.status === 'pending'
                                }
                                onClick={() =>
                                  action.mutate(() =>
                                    marketAPI.submit(
                                      current.service.id,
                                      current.version.id
                                    )
                                  )
                                }
                              >
                                {t('Submit for review')}
                              </Button>
                              {current.version.visibility === 'private' &&
                                current.tools.every(
                                  (tool) => tool.price_quota === 0
                                ) && (
                                  <Button
                                    disabled={
                                      action.isPending ||
                                      current.version.status === 'pending'
                                    }
                                    onClick={() =>
                                      action.mutate(async () => {
                                        await marketAPI.activate(
                                          current.service.id,
                                          current.version.id
                                        )
                                        setSelected({
                                          id: current.service.id,
                                          mode: 'published',
                                        })
                                      })
                                    }
                                  >
                                    {t('Validate and enable only for me')}
                                  </Button>
                                )}
                            </div>
                          ) : (
                            <FieldGroup>
                              <Field>
                                <FieldLabel htmlFor='market-review-note'>
                                  {t('Review reason')}
                                </FieldLabel>
                                <Textarea
                                  id='market-review-note'
                                  value={reviewNote}
                                  maxLength={1000}
                                  onChange={(e) =>
                                    setReviewNote(e.target.value)
                                  }
                                />
                              </Field>
                              <div className='flex gap-2'>
                                <Button
                                  disabled={
                                    review.isPending || !reviewNote.trim()
                                  }
                                  onClick={() =>
                                    review.mutate({
                                      serviceID: current.service.id,
                                      versionID: current.version.id,
                                      approve: true,
                                      note: reviewNote,
                                    })
                                  }
                                >
                                  {t('Approve and publish')}
                                </Button>
                                <Button
                                  variant='outline'
                                  disabled={
                                    review.isPending || !reviewNote.trim()
                                  }
                                  onClick={() =>
                                    review.mutate({
                                      serviceID: current.service.id,
                                      versionID: current.version.id,
                                      approve: false,
                                      note: reviewNote,
                                    })
                                  }
                                >
                                  {t('Reject')}
                                </Button>
                              </div>
                            </FieldGroup>
                          )}
                        </div>
                      )}
                      <Separator />
                      {selected.mode === 'published' &&
                        (installs.isPending ||
                          grants.isPending ||
                          (oauthEnabled && oauthClients.isPending)) && (
                          <p
                            role='status'
                            className='text-muted-foreground text-sm'
                          >
                            {t('Loading…')}
                          </p>
                        )}
                      {selected.mode === 'published' &&
                        (installs.isError ||
                          grants.isError ||
                          (oauthEnabled && oauthClients.isError)) && (
                          <div role='alert' className='space-y-2 text-sm'>
                            <p className='text-destructive'>
                              {t(
                                'Could not load tool access. Retry before changing permissions.'
                              )}
                            </p>
                            <Button
                              variant='outline'
                              onClick={() =>
                                void Promise.allSettled([
                                  installs.refetch(),
                                  grants.refetch(),
                                  ...(oauthEnabled
                                    ? [oauthClients.refetch()]
                                    : []),
                                ])
                              }
                            >
                              {t('Retry')}
                            </Button>
                          </div>
                        )}
                      {current.tools.map((tool) => {
                        const loaded = installs.data?.some(
                          (item) =>
                            item.client_id === client &&
                            item.tool_id === tool.tool_id &&
                            item.version_id === tool.version_id
                        )
                        const grant = grants.data?.find(
                          (item) =>
                            item.client_id === client &&
                            item.tool_id === tool.tool_id &&
                            item.version_id === tool.version_id &&
                            !item.revoked_at &&
                            item.expires_at > Date.now() / 1000
                        )
                        const availableGrant =
                          !!grant &&
                          grant.max_calls >
                            grant.successful_calls +
                              (grant.reserved_calls ?? 0) &&
                          grant.max_total_quota -
                            grant.spent_quota -
                            grant.reserved_quota >=
                            tool.price_quota &&
                          grant.max_price_quota >= tool.price_quota
                        const callsEnabled =
                          !!config.data &&
                          (current.version.execution_type === 'builtin'
                            ? config.data.builtin_enabled !== false
                            : config.data.enabled)
                        const setupHintID = `market-setup-${tool.tool_id}`
                        const showSetupHint = accessReady && config.isSuccess
                        const runLabel =
                          tool.price_quota === 0 &&
                          tool.billing_mode !== 'metered' &&
                          tool.billing_mode !== 'input_tokens' &&
                          !tool.provider_pricing
                            ? t('Run free tool')
                            : t('Run tool')
                        return (
                          <article
                            key={tool.tool_id}
                            className='min-w-0 space-y-3 border-b py-5 first:pt-0'
                            data-tool-version={tool.version_id}
                          >
                            <div className='flex flex-wrap justify-between gap-3'>
                              <h4 className='min-w-0 flex-1 basis-48 font-semibold break-all'>
                                {tool.name}
                              </h4>
                              <p className='text-sm font-medium tabular-nums'>
                                {tool.provider_pricing
                                  ? t(
                                      'Upstream price × {{multiplier}}; maximum {{amount}} per call',
                                      {
                                        multiplier:
                                          tool.provider_pricing.multiplier,
                                        amount: formatQuota(tool.price_quota),
                                      }
                                    )
                                  : tool.billing_mode === 'metered'
                                    ? usagePriceLabel(tool, formatQuota, t)
                                    : tool.billing_mode === 'input_tokens'
                                      ? t(
                                          '{{amount}} per million input tokens',
                                          {
                                            amount: formatQuota(
                                              tool.input_token_price_quota ?? 0
                                            ),
                                          }
                                        )
                                      : tool.price_quota === 0
                                        ? t('Free tool')
                                        : t('{{amount}} per successful call', {
                                            amount: formatQuota(
                                              tool.price_quota
                                            ),
                                          })}
                              </p>
                            </div>
                            <p className='text-muted-foreground max-w-[70ch] text-sm leading-6 break-words whitespace-pre-wrap'>
                              {tool.description}
                            </p>
                            <p className='text-muted-foreground text-xs break-words'>
                              {t('Declared permissions')}:{' '}
                              {marketPermissionList(tool.permissions, t)}
                            </p>
                            <details className='text-sm'>
                              <summary className='focus-visible:ring-ring w-fit cursor-pointer rounded-sm py-2 font-medium outline-none focus-visible:ring-2'>
                                {t('Parameter schema')}
                              </summary>
                              <pre
                                className='bg-muted mt-2 max-h-56 overflow-auto rounded-lg p-3 text-xs leading-5'
                                tabIndex={0}
                                aria-label={t('Parameter schema')}
                              >
                                {tool.input_schema}
                              </pre>
                            </details>
                            {selected.mode === 'published' && (
                              <div className='flex flex-wrap gap-2 [&_button]:min-h-11'>
                                <Button
                                  variant={
                                    accessReady && !availableGrant
                                      ? 'default'
                                      : 'outline'
                                  }
                                  aria-describedby={
                                    showSetupHint ? setupHintID : undefined
                                  }
                                  disabled={!accessReady || !client.trim()}
                                  onClick={() => setGrantTool(tool)}
                                >
                                  {grant
                                    ? t('New authorization')
                                    : t('Add and authorize tool')}
                                </Button>
                                {client === 'web-market' && (
                                  <Button
                                    variant={
                                      loaded && availableGrant && callsEnabled
                                        ? 'default'
                                        : 'outline'
                                    }
                                    aria-describedby={
                                      showSetupHint ? setupHintID : undefined
                                    }
                                    disabled={
                                      !accessReady ||
                                      !loaded ||
                                      !availableGrant ||
                                      !callsEnabled
                                    }
                                    onClick={() =>
                                      grant &&
                                      setCallTool({
                                        tool,
                                        grant,
                                        endpoint: current.version.endpoint,
                                      })
                                    }
                                  >
                                    {runLabel}
                                  </Button>
                                )}
                                <Button
                                  variant={
                                    accessReady && availableGrant && !loaded
                                      ? 'default'
                                      : 'outline'
                                  }
                                  aria-describedby={
                                    showSetupHint ? setupHintID : undefined
                                  }
                                  disabled={
                                    !accessReady ||
                                    action.isPending ||
                                    !client.trim()
                                  }
                                  onClick={() =>
                                    action.mutate(() =>
                                      marketAPI.install(
                                        {
                                          client_id: client,
                                          tool_id: tool.tool_id,
                                          version_id: tool.version_id,
                                        },
                                        !loaded
                                      )
                                    )
                                  }
                                >
                                  {loaded ? t('Unload') : t('Load')}
                                </Button>
                                {grant && (
                                  <Button
                                    variant='ghost'
                                    disabled={action.isPending || !accessReady}
                                    onClick={() =>
                                      action.mutate(() =>
                                        marketAPI.revokeGrant(grant.id)
                                      )
                                    }
                                  >
                                    {t('Revoke authorization')}
                                  </Button>
                                )}
                                {showSetupHint && (
                                  <MarketNextStep id={setupHintID}>
                                    {!callsEnabled
                                      ? t(
                                          'Tool calls are paused. You can manage access, but cannot run this tool yet.'
                                        )
                                      : !availableGrant
                                        ? grant
                                          ? t(
                                              'This authorization cannot cover another call. Create a new authorization with enough calls and spending allowance.'
                                            )
                                          : t(
                                              'Click Add and authorize tool. Review the limits; loading is included.'
                                            )
                                        : !loaded
                                          ? t(
                                              'This version is authorized. Click Load, then run the tool.'
                                            )
                                          : client !== 'web-market'
                                            ? t(
                                                'Ready in this client. Refresh its tool list.'
                                              )
                                            : t(
                                                'Click {{action}}, fill in the parameters, then confirm the call.',
                                                { action: runLabel }
                                              )}
                                  </MarketNextStep>
                                )}
                              </div>
                            )}
                          </article>
                        )
                      })}
                    </>
                  )}
                </section>
              ) : (
                <>
                  <TabsContent value='market' className='space-y-5 pt-4'>
                    <div className='bg-card grid items-end gap-4 rounded-xl p-4 sm:p-5 lg:grid-cols-[minmax(0,1fr)_16rem]'>
                      <form
                        className='min-w-0'
                        onSubmit={(e) => {
                          e.preventDefault()
                          setSearch(searchInput)
                          setOffset(0)
                        }}
                      >
                        <Field>
                          <FieldLabel htmlFor='market-search'>
                            {t('Search tools')}
                          </FieldLabel>
                          <div className='flex gap-2'>
                            <div className='relative min-w-0 flex-1'>
                              <Search
                                aria-hidden='true'
                                className='text-muted-foreground pointer-events-none absolute start-3 top-1/2 size-4 -translate-y-1/2'
                              />
                              <Input
                                id='market-search'
                                placeholder={t('Search tools')}
                                value={searchInput}
                                maxLength={120}
                                className='min-h-11 ps-9 text-base sm:text-sm'
                                onChange={(e) => setSearchInput(e.target.value)}
                              />
                            </div>
                            <Button
                              variant='outline'
                              type='submit'
                              className='min-h-11'
                            >
                              {t('Search')}
                            </Button>
                          </div>
                        </Field>
                      </form>
                      <Field>
                        <FieldLabel htmlFor='market-catalog-client'>
                          {t('Client')}
                        </FieldLabel>
                        <select
                          id='market-catalog-client'
                          className='border-input bg-background focus-visible:ring-ring min-h-11 w-full rounded-md border px-3 text-base outline-none focus-visible:ring-2 sm:text-sm'
                          value={client}
                          onChange={(event) => setClient(event.target.value)}
                        >
                          {clients.map((id) => (
                            <option key={id} value={id}>
                              {id === 'web-market' ? t('This browser') : id}
                            </option>
                          ))}
                        </select>
                      </Field>
                    </div>
                    <div
                      className='flex flex-wrap items-center gap-2'
                      role='group'
                      aria-label={t('All tools')}
                    >
                      <Button
                        variant={executionType === '' ? 'secondary' : 'outline'}
                        aria-pressed={executionType === ''}
                        className='min-h-11'
                        onClick={() => {
                          setExecutionType('')
                          setOffset(0)
                        }}
                      >
                        {t('All tools')}
                      </Button>
                      <Button
                        variant={
                          executionType === 'builtin' ? 'secondary' : 'outline'
                        }
                        aria-pressed={executionType === 'builtin'}
                        className='min-h-11'
                        onClick={() => {
                          setExecutionType('builtin')
                          setOffset(0)
                        }}
                      >
                        {t('Platform builtin')}
                      </Button>
                      <Button
                        variant={
                          executionType === 'remote' ? 'secondary' : 'outline'
                        }
                        aria-pressed={executionType === 'remote'}
                        className='min-h-11'
                        onClick={() => {
                          setExecutionType('remote')
                          setOffset(0)
                        }}
                      >
                        {t('Remote MCP')}
                      </Button>
                      {(search || executionType) && (
                        <Button
                          variant='ghost'
                          className='min-h-11'
                          onClick={() => {
                            setSearch('')
                            setSearchInput('')
                            setExecutionType('')
                            setOffset(0)
                          }}
                        >
                          {t('Clear filters')}
                        </Button>
                      )}
                    </div>
                    {catalog.isPending && (
                      <div
                        role='status'
                        className='grid gap-4 sm:grid-cols-2 xl:grid-cols-3'
                      >
                        <span className='sr-only'>{t('Loading…')}</span>
                        {[0, 1, 2].map((row) => (
                          <div
                            key={row}
                            aria-hidden='true'
                            className='min-h-52 space-y-4 rounded-xl border p-5'
                          >
                            <Skeleton className='h-5 w-40 rounded-sm' />
                            <Skeleton className='h-4 w-full max-w-xl rounded-sm' />
                            <Skeleton className='h-3 w-24 rounded-sm' />
                          </div>
                        ))}
                      </div>
                    )}
                    {catalog.isError && (
                      <div
                        role='alert'
                        className='bg-muted/40 flex flex-wrap items-center gap-3 rounded-lg p-4 text-sm'
                      >
                        <XCircle
                          aria-hidden='true'
                          className='text-destructive size-4 shrink-0'
                        />
                        <p className='flex-1'>{t('Could not load tools.')}</p>
                        <Button
                          variant='outline'
                          onClick={() => void catalog.refetch()}
                        >
                          {t('Retry')}
                        </Button>
                      </div>
                    )}
                    {catalog.data?.length === 0 && (
                      <Empty className='px-3 py-10'>
                        <EmptyHeader>
                          <EmptyMedia variant='icon'>
                            {search ? (
                              <PackageSearch aria-hidden='true' />
                            ) : (
                              <PackageX aria-hidden='true' />
                            )}
                          </EmptyMedia>
                          <EmptyTitle>
                            {t('No published tools found')}
                          </EmptyTitle>
                          <EmptyDescription>
                            {t(
                              'Try another search, or publish a Remote MCP service for review.'
                            )}
                          </EmptyDescription>
                        </EmptyHeader>
                        <EmptyContent>
                          <Button
                            variant='outline'
                            onClick={
                              search || executionType
                                ? () => {
                                    setSearch('')
                                    setSearchInput('')
                                    setExecutionType('')
                                    setOffset(0)
                                  }
                                : openPublisher
                            }
                          >
                            {search || executionType
                              ? t('Clear filters')
                              : t('Publish a tool')}
                          </Button>
                        </EmptyContent>
                      </Empty>
                    )}
                    {!!catalog.data?.length && browse(catalog.data)}
                    <div className='flex justify-between gap-2 sm:justify-end'>
                      <Button
                        variant='outline'
                        disabled={offset === 0}
                        onClick={() => setOffset(Math.max(0, offset - 30))}
                      >
                        {t('Previous')}
                      </Button>
                      <Button
                        variant='outline'
                        disabled={catalog.data?.length !== 30}
                        onClick={() => setOffset(offset + 30)}
                      >
                        {t('Next')}
                      </Button>
                    </div>
                    {!!favorites.data?.length && (
                      <>
                        <h3 className='pt-4 font-semibold'>{t('Favorites')}</h3>
                        {browse(favorites.data)}
                      </>
                    )}
                    <MarketMetaToolCard
                      config={config.data}
                      onConnect={() => chooseTab('connections')}
                    />
                    <details className='border-t pt-3'>
                      <summary className='min-h-11 cursor-pointer py-3 text-sm font-medium'>
                        {t('Use a tool in 3 steps')}
                      </summary>
                      <MarketUsageGuide />
                    </details>
                  </TabsContent>
                  <TabsContent value='mine' className='space-y-4 pt-4'>
                    {mine.isPending && (
                      <p
                        role='status'
                        className='text-muted-foreground py-6 text-sm'
                      >
                        {t('Loading…')}
                      </p>
                    )}
                    {mine.isError && (
                      <div
                        role='alert'
                        className='flex flex-wrap items-center gap-2 text-sm'
                      >
                        <XCircle
                          aria-hidden='true'
                          className='text-destructive size-4'
                        />
                        <p>{t('Could not load tools.')}</p>
                        <Button
                          variant='outline'
                          onClick={() => void mine.refetch()}
                        >
                          {t('Retry')}
                        </Button>
                      </div>
                    )}
                    {mine.data?.length === 0 && (
                      <Empty className='px-3 py-10'>
                        <EmptyHeader>
                          <EmptyMedia variant='icon'>
                            <Store aria-hidden='true' />
                          </EmptyMedia>
                          <EmptyTitle>
                            {t('You have not published any services yet.')}
                          </EmptyTitle>
                        </EmptyHeader>
                        <EmptyContent>
                          <Button variant='outline' onClick={openPublisher}>
                            {t('Publish a tool')}
                          </Button>
                        </EmptyContent>
                      </Empty>
                    )}
                    {mine.data?.map((item) => (
                      <div
                        key={item.id}
                        className='flex flex-wrap items-center justify-between gap-4 border-b py-5'
                      >
                        <div className='min-w-0 flex-1 basis-48 space-y-1.5'>
                          <p className='font-medium break-all'>
                            {item.name || item.id}
                          </p>
                          <p className='text-muted-foreground flex items-center gap-1.5 text-sm'>
                            <MarketStatusIcon value={item.status} />
                            {marketStatus(item.status, t)}
                          </p>
                        </div>
                        <div className='flex flex-wrap gap-2'>
                          {serviceDeletionSupported && (
                            <Button
                              variant='outline'
                              disabled={deletion.isPending}
                              onClick={() => requestDelete(item)}
                            >
                              {t('Delete')}
                            </Button>
                          )}
                          {item.draft_version_id && (
                            <Button
                              variant='outline'
                              onClick={() =>
                                setSelected({ id: item.id, mode: 'draft' })
                              }
                            >
                              {t('Open draft')}
                            </Button>
                          )}
                          {item.live_version_id && (
                            <>
                              <Button
                                variant='outline'
                                onClick={() =>
                                  setSelected({
                                    id: item.id,
                                    mode: 'published',
                                  })
                                }
                              >
                                {t('View')}
                              </Button>
                              <Button
                                variant='outline'
                                disabled={action.isPending}
                                onClick={() =>
                                  action.mutate(() =>
                                    marketAPI.pause(
                                      item.id,
                                      item.status === 'published'
                                    )
                                  )
                                }
                              >
                                {item.status === 'published'
                                  ? t('Pause')
                                  : t('Resume')}
                              </Button>
                            </>
                          )}
                        </div>
                      </div>
                    ))}
                  </TabsContent>
                  <TabsContent value='connections' className='pt-4'>
                    <Tabs
                      value={connectionPage}
                      onValueChange={(value) =>
                        setConnectionPage(String(value))
                      }
                      className='gap-5'
                    >
                      <TabsList aria-label={t('Connections and limits')}>
                        <TabsTrigger value='clients' className='min-h-10'>
                          {t('AI clients')}
                        </TabsTrigger>
                        <TabsTrigger value='servers' className='min-h-10'>
                          {t('Remote tools')}
                        </TabsTrigger>
                      </TabsList>
                      <TabsContent value='clients'>
                        {config.data && (
                          <MarketConnections
                            config={config.data}
                            onChooseClient={chooseClient}
                          />
                        )}
                      </TabsContent>
                      <TabsContent value='servers' className='space-y-5'>
                        {marketSupports(config.data, 'native_runtime') &&
                          user && (
                            <RemoteServers
                              key={user.id}
                              redirectURI={
                                marketSupports(
                                  config.data,
                                  'provider_mcp_oauth'
                                )
                                  ? remoteOAuthRedirectURI(
                                      config.data
                                        ?.provider_mcp_oauth_redirect_uri
                                    )
                                  : undefined
                              }
                              callback={providerCallback}
                              clearCallback={clearProviderCallback}
                            />
                          )}
                        {config.isSuccess &&
                          !marketSupports(config.data, 'native_runtime') && (
                            <Button variant='outline' onClick={openPublisher}>
                              {t('Connect a remote MCP server')}
                            </Button>
                          )}
                        <ProviderOAuthConnections
                          available={marketSupports(
                            config.data,
                            'provider_mcp_oauth'
                          )}
                          redirectURI={
                            config.data?.provider_mcp_oauth_redirect_uri
                          }
                        />
                      </TabsContent>
                    </Tabs>
                  </TabsContent>
                  <TabsContent value='records' className='space-y-6 pt-4'>
                    <MarketRecords
                      calls={calls}
                      income={income}
                      callsOffset={callsOffset}
                      incomeOffset={incomeOffset}
                      onCallsOffset={setCallsOffset}
                      onIncomeOffset={setIncomeOffset}
                      record={record}
                      formatQuota={formatQuota}
                      onViewResult={(id) =>
                        action.mutate(async () => {
                          setRecord(await marketAPI.result(id))
                        })
                      }
                    />
                  </TabsContent>
                  {(user?.role ?? 0) >= 10 && (
                    <TabsContent value='review' className='space-y-6 pt-4'>
                      <MarketReviewQueue
                        reviews={reviews}
                        config={config.data}
                        canConfigure={(user?.role ?? 0) >= 100}
                        deleteSupported={serviceDeletionSupported}
                        deleting={deletion.isPending}
                        onReview={(id) => setSelected({ id, mode: 'review' })}
                        onDelete={requestDelete}
                      />
                    </TabsContent>
                  )}
                </>
              )}
            </Tabs>
          )}
          {(action.isPending || review.isPending) && (
            <p role='status' className='text-muted-foreground text-sm'>
              {t('Processing…')}
            </p>
          )}
          {(action.isError || review.isError) && (
            <div role='alert' className='space-y-2 text-sm'>
              <p className='text-destructive'>
                {t(
                  marketErrorKey(review.isError ? review.error : action.error)
                )}
              </p>
              <Button
                variant='outline'
                onClick={() => {
                  action.reset()
                  review.reset()
                  void cache.invalidateQueries({ queryKey: key })
                }}
              >
                {t('Refresh')}
              </Button>
            </div>
          )}
          {grantTool && current && (
            <GrantDialog
              tool={grantTool}
              endpoint={current.version.endpoint}
              clientID={client}
              onClose={() => setGrantTool(null)}
            />
          )}
          {callTool && (
            <CallDialog
              tool={callTool.tool}
              grant={
                grants.data?.find((row) => row.id === callTool.grant.id) ??
                callTool.grant
              }
              endpoint={callTool.endpoint}
              onClose={() => setCallTool(null)}
            />
          )}
        </div>
      </SectionPageLayout.Content>
    </SectionPageLayout>
  )
}
