/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { isAxiosError } from 'axios'
import { useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Dialog } from '@/components/dialog'
import { ErrorState } from '@/components/error-state'
import { LoadingState } from '@/components/loading-state'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import {
  microsToUsd,
  usdToMicros,
} from '@/features/channels/components/native-model-draft'
import {
  getNativeConfiguration,
  nativeRequest,
  NATIVE_ROOT,
  readNativeRoutingScope,
  type NativeRoutingScope,
  type NativeVersion,
} from '@/features/channels/native-api'
import { readNativeUsersScope } from '@/features/native-users/access'
import { ROLE } from '@/lib/roles'
import { getServerErrorMessage } from '@/lib/server-error-message'
import { useAuthStore } from '@/stores/auth-store'

import {
  routingGroupDisplayName,
  saveRoutingGroup,
  type GroupEditor,
} from './group-pricing-api'
import { GroupPricingDialog } from './group-pricing-dialog'
import {
  fractionText,
  priceRateText,
  readPriceRules,
} from './native-price-rules'
import {
  effectiveOfficialPrice,
  officialPriceIds,
  officialPriceReference,
  previewOfficialGroupMultiplier,
  previewOfficialPricingRequirement,
  publishOfficialPrice,
  type OfficialPricePreview,
} from './official-price-api'
import { OfficialPriceEditor } from './official-price-editor'
import {
  originalGroupDescriptions,
  readPricingSourceSnapshot,
} from './pricing-source-snapshot-api'

type MissingPrices = { models: string[]; groups: string[] }

function readMissingOfficialPrices(error: unknown): MissingPrices | null {
  const response = isAxiosError(error) ? error.response?.data : null
  if (response?.code !== 'OFFICIAL_PRICING_INCOMPLETE') {
    return null
  }
  const ids = (values: unknown) =>
    Array.isArray(values)
      ? values.filter((value): value is string => typeof value === 'string')
      : []
  return {
    models: ids(response.data?.models),
    groups: ids(response.data?.groups),
  }
}

export function NativePricingManagement({
  groupWorkspace = false,
}: {
  groupWorkspace?: boolean
}) {
  const { t } = useTranslation()
  const auth = useAuthStore((state) => state.auth)
  const scope = readNativeRoutingScope(auth)
  if (!scope) {
    return (
      <Alert variant='destructive'>
        <AlertDescription>
          {t('Administrator access required')}
        </AlertDescription>
      </Alert>
    )
  }
  return (
    <PricingWorkspace
      key={`${scope.userId}:${scope.sessionId}:${scope.role}:${groupWorkspace}`}
      scope={scope}
      groupWorkspace={groupWorkspace}
    />
  )
}

function PricingWorkspace({
  scope,
  groupWorkspace,
}: {
  scope: NativeRoutingScope
  groupWorkspace: boolean
}) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const configurationQueryKey = [
    'native-routing-configuration',
    scope.userId,
    scope.sessionId,
    scope.role,
  ]
  const query = useQuery({
    queryKey: configurationQueryKey,
    queryFn: () => getNativeConfiguration(scope),
    gcTime: 0,
    refetchOnWindowFocus: false,
    retry: false,
  })
  const snapshotScope = readNativeUsersScope()
  const snapshot = useQuery({
    queryKey: [
      'pricing-source-snapshot',
      scope.userId,
      scope.sessionId,
      scope.role,
    ],
    queryFn: ({ signal }) => {
      if (!snapshotScope) {
        throw new Error('Administrator session required')
      }
      return readPricingSourceSnapshot(snapshotScope, signal)
    },
    enabled: groupWorkspace && !!snapshotScope,
    retry: false,
    staleTime: 60_000,
    gcTime: 0,
    refetchOnWindowFocus: false,
  })
  const [search, setSearch] = useState('')
  const [page, setPage] = useState(1)
  const officialChoices = useId()
  const modelTrigger = useRef<HTMLButtonElement | null>(null)
  const [officialModel, setOfficialModel] = useState<string | null>(null)
  const [modelInput, setModelInput] = useState('')
  const [groupEditor, setGroupEditor] = useState<GroupEditor | null>(null)
  const [groupEdits, setGroupEdits] = useState(() => new Map<string, string>())
  const [error, setError] = useState<string | null>(null)
  const [missingPrices, setMissingPrices] = useState<MissingPrices | null>(null)
  const [requirementPreview, setRequirementPreview] =
    useState<OfficialPricePreview | null>(null)
  const [busy, setBusy] = useState(false)
  const pending = useRef(false)
  const configuration = query.data

  async function refresh() {
    await query.refetch()
    await client.invalidateQueries({ queryKey: ['pricing'] })
  }
  if (query.isPending) {
    return <LoadingState />
  }
  if (query.isError && !configuration) {
    return (
      <ErrorState
        description={
          getServerErrorMessage(query.error) ?? t('Failed to load data')
        }
        onRetry={() => void query.refetch()}
      />
    )
  }
  if (!configuration) {
    return null
  }

  const catalog = configuration.bindings.official_prices
  const needle = search.trim().toLowerCase()
  const modelIds = [
    ...new Set([
      ...officialPriceIds(catalog),
      ...configuration.routing.routes.map((route) => route.model),
    ]),
  ].sort()
  const officialPrices = modelIds.filter((model) =>
    model.toLowerCase().includes(needle)
  )
  const officialLastPage = Math.max(1, Math.ceil(officialPrices.length / 20))
  const officialPage = Math.min(page, officialLastPage)
  const unavailable = busy || query.isError
  const requiresPrices = catalog?.require_verified === true
  const requirementAction = requiresPrices
    ? t('Stop requiring official prices')
    : t('Require official prices')
  const groupDescriptions = originalGroupDescriptions(snapshot.data)
  const officialGroupMultipliers = catalog?.group_multipliers_ppm
  let rules: ReturnType<typeof readPriceRules> = []
  try {
    rules = readPriceRules(configuration.prices)
  } catch (cause) {
    return (
      <ErrorState
        description={getServerErrorMessage(cause) ?? t('Invalid configuration')}
        onRetry={() => void query.refetch()}
      />
    )
  }
  const groupedMultipliers = new Map<string, Set<number>>()
  const liveGroups = new Set(
    configuration.routing.groups
      .filter((group) => group.enabled)
      .map((group) => group.name)
  )
  const liveRoutes = new Set(
    configuration.routing.routes
      .filter(
        (route) =>
          route.enabled &&
          liveGroups.has(route.group) &&
          route.speeds.includes('standard')
      )
      .map((route) => JSON.stringify([route.model, route.group]))
  )
  const routingPrices = new Map<string, (typeof rules)[number][]>()
  for (const rule of rules) {
    if (rule.speed !== 'standard') {
      continue
    }
    const values = groupedMultipliers.get(rule.group) ?? new Set<number>()
    values.add(rule.group_multiplier_ppm)
    groupedMultipliers.set(rule.group, values)
    if (liveRoutes.has(JSON.stringify([rule.model, rule.group]))) {
      const modelPrices = routingPrices.get(rule.model) ?? []
      modelPrices.push(rule)
      routingPrices.set(rule.model, modelPrices)
    }
  }

  async function changeRequirement(publish: boolean) {
    if (!configuration || pending.current) {
      return
    }
    pending.current = true
    setBusy(true)
    setError(null)
    setMissingPrices(null)
    try {
      if (publish && requirementPreview) {
        await publishOfficialPrice(scope, requirementPreview)
        setRequirementPreview(null)
        await refresh()
      } else {
        setRequirementPreview(
          await previewOfficialPricingRequirement(
            scope,
            configuration,
            !requiresPrices
          )
        )
      }
    } catch (cause) {
      const missing = readMissingOfficialPrices(cause)
      if (missing && (missing.models.length || missing.groups.length)) {
        setRequirementPreview(null)
        setMissingPrices(missing)
      } else {
        setError(
          getServerErrorMessage(cause) ??
            (cause instanceof Error ? t(cause.message) : t('Failed to save'))
        )
      }
    } finally {
      pending.current = false
      setBusy(false)
    }
  }

  async function saveGroupMultiplier(
    name: string,
    multiplier: number | null,
    writeCatalog: boolean
  ) {
    if (!configuration || pending.current) {
      return
    }
    if (
      multiplier === null ||
      multiplier > 1_000_000_000 ||
      (multiplier === 0 &&
        rules.some(
          (rule) => rule.group === name && rule.billing_mode === 'upstream_cost'
        ))
    ) {
      setError(
        t(
          'Enter a valid multiplier from 0 to 1000. Upstream-cost rules require a value above zero.'
        )
      )
      return
    }
    pending.current = true
    setBusy(true)
    setError(null)
    try {
      const version = configuration.version
      let receipt: { version: NativeVersion }
      if (writeCatalog) {
        const preview = await previewOfficialGroupMultiplier(
          scope,
          configuration,
          name,
          multiplier
        )
        if (!preview?.prepared) {
          throw new Error(
            t('The routing snapshot changed. Reload before continuing.')
          )
        }
        receipt = await nativeRequest(
          scope,
          'PUT',
          `${NATIVE_ROOT}/configuration`,
          {
            ...preview.body,
            confirmation_digest: preview.digest,
          }
        )
      } else {
        const path = `${NATIVE_ROOT}/prices`
        const body = {
          expected_version: version,
          prices: {
            version: version.pricing + 1,
            rules: configuration.prices.rules.map((rule) =>
              rule.group === name &&
              rule.speed === 'standard' &&
              rule.billing_mode !== 'official_flat'
                ? { ...rule, group_multiplier_ppm: multiplier }
                : rule
            ),
          },
        }
        const { confirmation_digest } = await nativeRequest<{
          confirmation_digest: string
        }>(scope, 'POST', `${path}/preview`, body)
        if (!/^[0-9a-f]{64}$/.test(confirmation_digest)) {
          throw new Error(
            t('The preview did not return a confirmation digest.')
          )
        }
        receipt = await nativeRequest(scope, 'PUT', path, {
          ...body,
          confirmation_digest,
        })
      }
      if (receipt.version.pricing !== version.pricing + 1) {
        throw new Error(
          t('The save result is unknown. Reload before continuing.')
        )
      }
      await refresh()
      setGroupEdits((edits) => {
        const next = new Map(edits)
        next.delete(name)
        return next
      })
      toast.success(t('Prices published successfully'))
    } catch (cause) {
      setError(
        getServerErrorMessage(cause) ??
          (cause instanceof Error ? cause.message : t('Failed to save'))
      )
    } finally {
      pending.current = false
      setBusy(false)
    }
  }

  const groupPrices = (
    <div className='space-y-3 rounded-lg border p-4'>
      <div className='flex justify-end'>
        <Button
          type='button'
          disabled={unavailable}
          onClick={() => setGroupEditor({ operation: 'create' })}
        >
          {t('Add group')}
        </Button>
      </div>
      <Table aria-busy={busy}>
        <TableHeader>
          <TableRow>
            <TableHead>{t('Display name')}</TableHead>
            <TableHead>{t('Group ID')}</TableHead>
            <TableHead>{t('Original group description')}</TableHead>
            <TableHead>{t('Group multiplier')}</TableHead>
            <TableHead>{t('Status')}</TableHead>
            <TableHead className='min-w-36 text-right'>
              {t('Actions')}
            </TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {[...configuration.routing.groups]
            .sort((left, right) => left.name.localeCompare(right.name))
            .map(({ name, enabled }) => {
              const displayName = routingGroupDisplayName(configuration, name)
              const values = groupedMultipliers.get(name)
              const official =
                !!officialGroupMultipliers &&
                Object.hasOwn(officialGroupMultipliers, name)
              const uniform = official
                ? officialGroupMultipliers[name]
                : values?.size === 1
                  ? values.values().next().value
                  : undefined
              const value =
                groupEdits.get(name) ??
                (uniform === undefined ? '' : microsToUsd(uniform))
              const multiplier = usdToMicros(value.trim())
              const changed = value.trim() !== '' && multiplier !== uniform
              const writeCatalog = official || !values?.size
              return (
                <TableRow key={name}>
                  <TableCell className='font-medium'>{displayName}</TableCell>
                  <TableCell className='font-mono'>{name}</TableCell>
                  <TableCell className='whitespace-normal'>
                    {groupDescriptions.get(name) ?? '—'}
                  </TableCell>
                  <TableCell>
                    <Input
                      className='w-32 tabular-nums'
                      aria-label={`${t('Group multiplier')} · ${name}`}
                      inputMode='decimal'
                      value={value}
                      placeholder={
                        uniform !== undefined
                          ? undefined
                          : values?.size
                            ? t('Mixed price multipliers')
                            : t('Unset price')
                      }
                      disabled={unavailable}
                      onChange={(event) => {
                        const nextValue = event.target.value
                        setGroupEdits((edits) =>
                          new Map(edits).set(name, nextValue)
                        )
                      }}
                    />
                  </TableCell>
                  <TableCell>
                    <Badge variant={enabled ? 'success' : 'secondary'}>
                      {enabled ? t('Enabled') : t('Disabled')}
                    </Badge>
                  </TableCell>
                  <TableCell className='text-right'>
                    <div className='flex flex-wrap justify-end gap-1'>
                      {changed && (
                        <Button
                          type='button'
                          size='sm'
                          disabled={unavailable}
                          onClick={() =>
                            saveGroupMultiplier(name, multiplier, writeCatalog)
                          }
                        >
                          {t('Confirm')}
                        </Button>
                      )}
                      <Button
                        type='button'
                        variant='ghost'
                        size='sm'
                        disabled={unavailable}
                        aria-label={`${enabled ? t('Disable') : t('Enable')} · ${name}`}
                        onClick={() =>
                          setGroupEditor({
                            operation: 'set_enabled',
                            group: name,
                            displayName,
                            enabled: !enabled,
                          })
                        }
                      >
                        {enabled ? t('Disable') : t('Enable')}
                      </Button>
                      <Button
                        type='button'
                        variant='ghost'
                        size='sm'
                        disabled={unavailable}
                        aria-label={`${t('Rename group')} · ${name}`}
                        onClick={() =>
                          setGroupEditor({
                            operation: 'rename',
                            group: name,
                            displayName,
                          })
                        }
                      >
                        {t('Rename')}
                      </Button>
                      <Button
                        type='button'
                        variant='ghost'
                        size='sm'
                        disabled={unavailable}
                        aria-label={`${t('Delete group')} · ${name}`}
                        onClick={() =>
                          setGroupEditor({
                            operation: 'delete',
                            group: name,
                            displayName,
                          })
                        }
                      >
                        {t('Delete')}
                      </Button>
                    </div>
                  </TableCell>
                </TableRow>
              )
            })}
        </TableBody>
      </Table>
      {groupEditor && (
        <GroupPricingDialog
          editor={groupEditor}
          busy={busy}
          onClose={() => setGroupEditor(null)}
          onSave={async (change) => {
            if (pending.current) {
              return
            }
            pending.current = true
            setBusy(true)
            try {
              const latest = await saveRoutingGroup(
                scope,
                configuration.version,
                change
              )
              client.setQueryData(configurationQueryKey, latest)
              if (change.operation === 'delete') {
                setGroupEdits((edits) => {
                  const next = new Map(edits)
                  next.delete(change.group)
                  return next
                })
              }
              setGroupEditor(null)
              await client.invalidateQueries({ queryKey: ['pricing'] })
              toast.success(t('Group updated.'))
            } finally {
              pending.current = false
              setBusy(false)
            }
          }}
        />
      )}
    </div>
  )
  const officialCatalog = (
    <div className='space-y-4'>
      <p className='text-muted-foreground text-xs tabular-nums'>
        {t('Published version')}: {configuration.version.pricing}
      </p>
      <div className='flex flex-wrap items-center gap-3'>
        <Input
          className='min-w-0 sm:max-w-sm'
          aria-label={t('Search models')}
          placeholder={t('Search models')}
          value={search}
          onChange={(event) => {
            setSearch(event.target.value)
            setPage(1)
          }}
        />
        <Button
          type='button'
          disabled={unavailable}
          onClick={(event) => {
            modelTrigger.current = event.currentTarget
            setModelInput(search.trim())
            setOfficialModel('')
          }}
        >
          {t('Add Model')}
        </Button>
        {scope.role === ROLE.SUPER_ADMIN && (
          <Button
            type='button'
            variant='outline'
            disabled={unavailable}
            onClick={() => void changeRequirement(false)}
          >
            {requirementAction}
          </Button>
        )}
      </div>
      <p className='text-muted-foreground text-xs sm:hidden'>USD / 1M tokens</p>
      <Table className='w-full text-xs max-sm:block sm:min-w-[42rem] sm:text-sm'>
        <TableHeader className='max-sm:sr-only'>
          <TableRow>
            <TableHead className='whitespace-normal'>{t('Model ID')}</TableHead>
            <TableHead className='whitespace-normal'>
              {t('Input price (USD / 1M tokens)')}
            </TableHead>
            <TableHead className='whitespace-normal'>
              {t('Output price (USD / 1M tokens)')}
            </TableHead>
            <TableHead className='hidden sm:table-cell'>
              {t('Source')}
            </TableHead>
            <TableHead className='text-right'>{t('Actions')}</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody className='max-sm:block max-sm:[&>tr]:h-auto'>
          {officialPrices
            .slice((officialPage - 1) * 20, officialPage * 20)
            .map((model) => {
              const price = effectiveOfficialPrice(catalog, model)
              const reference = officialPriceReference(catalog, model)
              const published = routingPrices.get(model) ?? []
              const routingRate = (meter: 'input' | 'output') => {
                const values = published
                  .filter((rule) => rule.rates.request === 0)
                  .map((rule) => priceRateText(rule, meter))
                return (
                  [...new Set(values.filter((value) => value !== null))].join(
                    ' / '
                  ) || '—'
                )
              }
              return (
                <TableRow
                  key={model}
                  className='max-sm:grid max-sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto] max-sm:items-center max-sm:gap-x-2 max-sm:gap-y-1 max-sm:py-4 max-sm:[&>td]:p-0'
                >
                  <TableCell className='font-mono [overflow-wrap:anywhere] whitespace-normal max-sm:col-span-2'>
                    {model}
                    {reference && (
                      <div className='text-muted-foreground text-xs'>
                        {t('Follows {{model}}', { model: reference })}
                      </div>
                    )}
                  </TableCell>
                  {(['input', 'output'] as const).map((meter) => (
                    <TableCell
                      key={meter}
                      className='tabular-nums max-sm:row-start-2 max-sm:[overflow-wrap:anywhere] max-sm:whitespace-normal'
                    >
                      <span
                        aria-hidden='true'
                        data-meter={
                          meter === 'input' ? t('Input') : t('Output')
                        }
                        className='text-muted-foreground me-1 before:content-[attr(data-meter)] sm:hidden'
                      />
                      {price?.tiered
                        ? (fractionText(price.tiered.tiers[0]?.rates[meter]) ??
                          '—')
                        : price
                          ? microsToUsd(price.rates[meter])
                          : routingRate(meter)}
                      {price?.tiered &&
                        (price.tiered.tiers.length > 1 ||
                          price.tiered.calendar) && (
                          <span className='text-muted-foreground ms-2 text-xs'>
                            {t('Tiered pricing')}
                          </span>
                        )}
                    </TableCell>
                  ))}
                  <TableCell className='hidden max-w-60 break-all whitespace-normal sm:table-cell'>
                    {price?.source ??
                      (published.length
                        ? t('Published routing price')
                        : t('No official price'))}
                  </TableCell>
                  <TableCell className='text-right max-sm:col-start-3 max-sm:row-span-2 max-sm:row-start-1'>
                    <Button
                      type='button'
                      variant='ghost'
                      className='max-sm:min-h-11 max-sm:px-2'
                      disabled={unavailable}
                      onClick={(event) => {
                        modelTrigger.current = event.currentTarget
                        setOfficialModel(model)
                      }}
                    >
                      {price ? t('Edit') : t('Add price')}
                    </Button>
                  </TableCell>
                </TableRow>
              )
            })}
          {officialPrices.length === 0 && (
            <TableRow>
              <TableCell colSpan={5}>{t('No models found')}</TableCell>
            </TableRow>
          )}
        </TableBody>
      </Table>
      {officialLastPage > 1 && (
        <div className='flex flex-wrap items-center justify-center gap-3 sm:justify-end max-sm:[&>button]:min-h-11'>
          <span className='text-muted-foreground text-sm'>
            {t('Page {{current}} of {{total}}', {
              current: officialPage,
              total: officialLastPage,
            })}
          </span>
          <Button
            type='button'
            variant='outline'
            disabled={officialPage === 1}
            onClick={() => setPage(officialPage - 1)}
          >
            {t('Previous page')}
          </Button>
          <Button
            type='button'
            variant='outline'
            disabled={officialPage === officialLastPage}
            onClick={() => setPage(officialPage + 1)}
          >
            {t('Next page')}
          </Button>
        </div>
      )}
    </div>
  )
  return (
    <section
      className='@container/prices min-w-0 space-y-7'
      aria-label={t(groupWorkspace ? 'Group Pricing' : 'Model Pricing')}
    >
      {error && (
        <Alert variant='destructive' role='alert'>
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      {missingPrices && (
        <Alert variant='destructive' role='alert'>
          <AlertDescription className='space-y-2'>
            {(
              [
                ['Models missing official prices', missingPrices.models],
                ['Groups missing a multiplier', missingPrices.groups],
              ] as const
            ).map(
              ([label, ids]) =>
                ids.length > 0 && (
                  <div key={label}>
                    <p className='font-medium'>{t(label)}</p>
                    <ul className='list-disc ps-4'>
                      {ids.map((id) => (
                        <li className='font-mono break-all' key={id}>
                          {id}
                        </li>
                      ))}
                    </ul>
                  </div>
                )
            )}
          </AlertDescription>
        </Alert>
      )}
      {query.isError && (
        <Alert variant='destructive'>
          <AlertDescription>{t('Failed to load data')}</AlertDescription>
        </Alert>
      )}
      {groupWorkspace ? groupPrices : officialCatalog}
      {requirementPreview && (
        <Dialog
          open
          onOpenChange={(open) => {
            if (!open && !busy) {
              setRequirementPreview(null)
              setError(null)
            }
          }}
          title={requirementAction}
          description={
            requiresPrices
              ? t(
                  'Existing price rules can continue to serve paid models without an official price.'
                )
              : t(
                  'Paid models must have an official price and a group multiplier. Past charges are kept.'
                )
          }
          footer={
            <>
              <Button
                type='button'
                variant='ghost'
                disabled={busy}
                onClick={() => {
                  setRequirementPreview(null)
                  setError(null)
                }}
              >
                {t('Cancel')}
              </Button>
              <Button
                type='button'
                disabled={busy}
                onClick={() => void changeRequirement(true)}
              >
                {t('Confirm and publish')}
              </Button>
            </>
          }
        >
          {error && (
            <p className='text-destructive' role='alert'>
              {error}
            </p>
          )}
        </Dialog>
      )}
      {!groupWorkspace && officialModel !== null && (
        <Dialog
          open
          onOpenChange={(open) => {
            if (!open) {
              setOfficialModel(null)
            }
          }}
          bodyClassName='[&_input]:bg-background [&_input]:border-border [&_input:focus-visible]:border-ring'
          finalFocus={() => modelTrigger.current ?? false}
          title={t('Official base price')}
        >
          {officialModel ? (
            <OfficialPriceEditor
              scope={scope}
              configuration={configuration}
              model={officialModel}
              officialOnly
              onPublished={refresh}
            />
          ) : (
            <form
              className='space-y-3'
              onSubmit={(event) => {
                event.preventDefault()
                if (modelInput.trim()) {
                  setOfficialModel(modelInput.trim())
                }
              }}
            >
              <label className='block space-y-1 text-sm'>
                <span>{t('Model ID')}</span>
                <Input
                  value={modelInput}
                  list={officialChoices}
                  autoFocus
                  maxLength={256}
                  onChange={(event) => setModelInput(event.target.value)}
                />
              </label>
              <datalist id={officialChoices}>
                {[
                  ...new Set([
                    ...modelIds,
                    ...Object.values(
                      configuration.bindings.discoveries
                    ).flatMap((discovery) => discovery.models),
                  ]),
                ]
                  .sort()
                  .map((id) => (
                    <option key={id} value={id} />
                  ))}
              </datalist>
              <Button type='submit' disabled={!modelInput.trim()}>
                {t('Open')}
              </Button>
            </form>
          )}
        </Dialog>
      )}
    </section>
  )
}
