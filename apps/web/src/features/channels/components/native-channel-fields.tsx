/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useMutation } from '@tanstack/react-query'
import {
  ChevronDown,
  CircuitBoard,
  Layers,
  ListFilter,
  LoaderCircle,
  Plug,
  SlidersHorizontal,
  X,
} from 'lucide-react'
import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Combobox } from '@/components/ui/combobox'
import { Input } from '@/components/ui/input'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { getServerErrorMessage } from '@/lib/server-error-message'

import { nativeGenerationPreview } from '../lib/native-generation-preview'
import {
  detectUpstreamApi,
  presetProtocolEndpoint,
  resolveNativeProvider,
} from '../lib/native-provider'
import {
  commonChannelTargetValue,
  nativeProtocolLabel,
  nativeProtocols,
  readChannelDraft,
  toggleChannelAttachment,
  updateChannelAttachment,
  updateNativeContextDestination,
  type NativeChannelDraft,
} from '../lib/native-routing-form'
import {
  parseNativeDocument,
  stringifyNativeDocument,
  type NativeConfiguration,
} from '../native-api'
import { NativeChannelModelsFields } from './native-channel-models-fields'
import { NativeProviderLogo } from './native-provider-logo'

export function NativeChannelTagField({
  document,
  disabled,
  onChange,
}: {
  document: string
  disabled: boolean
  onChange: (document: string) => void
}) {
  const { t } = useTranslation()
  const draft = readChannelDraft(document)
  if (!draft) return null
  return (
    <label className='block min-w-0 space-y-2'>
      <span className='text-sm font-medium'>{t('Tag')}</span>
      <Input
        className='min-h-11'
        value={draft.tag ?? ''}
        disabled={disabled}
        onChange={(event) =>
          onChange(
            stringifyNativeDocument({ ...draft, tag: event.target.value }, 2)
          )
        }
      />
    </label>
  )
}

function ChannelSectionNav({ prefix }: { prefix: string }) {
  const { t } = useTranslation()
  const nav = useRef<HTMLElement>(null)
  const navigating = useRef(false)
  const [active, setActive] = useState(0)
  const items = [
    [t('Basic Information'), SlidersHorizontal],
    [t('Connection'), Plug],
    [t('Routing'), CircuitBoard],
    [t('Models'), Layers],
  ] as const
  useEffect(() => {
    const bar = nav.current
    const fields = bar?.parentElement
    const viewport = fields?.parentElement
    if (!bar || !fields || !viewport) return
    const sections = [
      ...fields.querySelectorAll<HTMLElement>(':scope > section'),
    ]
    function update() {
      if (!bar || !viewport || !viewport.clientHeight) return
      const top = bar.getBoundingClientRect().bottom + 24
      const atEnd =
        viewport.scrollTop > 0 &&
        viewport.scrollTop + viewport.clientHeight >= viewport.scrollHeight - 1
      // Several sections can share the same final scroll position. Keep the
      // selected heading highlighted until the user starts scrolling again.
      if (navigating.current) return
      let index = sections.length - 1
      while (
        !atEnd &&
        index > 0 &&
        sections[index].getBoundingClientRect().top > top
      ) {
        index--
      }
      setActive(index)
    }
    const interrupt = () => {
      navigating.current = false
    }
    update()
    viewport.addEventListener('wheel', interrupt, { passive: true })
    viewport.addEventListener('pointerdown', interrupt, { passive: true })
    viewport.addEventListener('keydown', interrupt)
    viewport.addEventListener('scroll', update, { passive: true })
    return () => {
      viewport.removeEventListener('scroll', update)
      viewport.removeEventListener('wheel', interrupt)
      viewport.removeEventListener('pointerdown', interrupt)
      viewport.removeEventListener('keydown', interrupt)
    }
  }, [])
  useEffect(() => {
    const bar = nav.current
    const item = bar?.children[active]
    if (!bar || !item || bar.scrollWidth <= bar.clientWidth) return
    const { left, right } = item.getBoundingClientRect()
    const bounds = bar.getBoundingClientRect()
    if (left < bounds.left || right > bounds.right) {
      bar.scrollLeft +=
        left < bounds.left ? left - bounds.left : right - bounds.right
    }
  }, [active])
  return (
    <nav
      ref={nav}
      aria-label={t('Go to a settings section')}
      className='bg-popover sticky top-0 z-10 flex min-w-0 [scrollbar-width:none] overflow-x-auto border-b [@media(max-height:28rem)]:static'
    >
      {items.map(([title, Icon], index) => (
        <button
          key={index}
          type='button'
          aria-controls={prefix + index}
          aria-current={active === index ? 'location' : undefined}
          onClick={(event) => {
            const section = event.currentTarget.ownerDocument.getElementById(
              prefix + index
            )
            navigating.current = true
            setActive(index)
            section?.focus({ preventScroll: true })
            section?.scrollIntoView?.({
              block: 'start',
              behavior: window.matchMedia?.('(prefers-reduced-motion: reduce)')
                .matches
                ? 'instant'
                : 'smooth',
            })
          }}
          className='text-muted-foreground hover:text-foreground aria-[current=location]:text-primary aria-[current=location]:border-primary focus-visible:outline-ring inline-flex min-h-11 flex-1 cursor-pointer items-center justify-center gap-2 border-b-2 border-transparent px-2 text-sm font-medium whitespace-nowrap transition-colors focus-visible:outline-2 focus-visible:-outline-offset-2 motion-reduce:transition-none'
        >
          <Icon
            aria-hidden
            className='hidden size-4 shrink-0 @min-[34rem]/routing:block'
          />
          {title}
        </button>
      ))}
    </nav>
  )
}

function ChannelFilter({
  label,
  value,
  onChange,
}: {
  label: string
  value: string
  onChange: (value: string) => void
}) {
  const { t } = useTranslation()
  const input = useRef<HTMLInputElement>(null)
  return (
    <div className='relative min-w-0'>
      <ListFilter
        aria-hidden
        className='text-muted-foreground pointer-events-none absolute start-3 top-1/2 size-4 -translate-y-1/2'
      />
      <Input
        ref={input}
        className='min-h-11 ps-10 pe-12'
        aria-label={label}
        placeholder={label}
        value={value}
        autoComplete='off'
        onKeyDown={(event) => {
          if (event.key === 'Enter') event.preventDefault()
        }}
        onChange={(event) => onChange(event.target.value)}
      />
      {value && (
        <Button
          type='button'
          variant='ghost'
          aria-label={t('Clear search')}
          className='absolute end-0 top-0 size-11'
          onClick={() => {
            onChange('')
            input.current?.focus()
          }}
        >
          <X aria-hidden className='size-4' />
        </Button>
      )}
    </div>
  )
}

const catalogPageSize = 50

function ChannelModelCatalog({
  disabled,
  fetchModels,
  fetchDraftModels,
  draftSecret,
  fetchCatalogOnOpen,
  savedModels,
  routes,
  groups,
  draft,
  onApply,
  onMap,
  onRemove,
  onCreate,
}: {
  disabled: boolean
  fetchModels?: () => Promise<string[]>
  fetchDraftModels?: (secret: string) => Promise<string[]>
  draftSecret?: string
  fetchCatalogOnOpen?: boolean
  savedModels?: readonly string[]
  routes: NativeConfiguration['routing']['routes']
  groups: string[]
  draft: NativeChannelDraft | null
  onApply: (routes: NativeConfiguration['routing']['routes']) => void
  onMap: (
    route: NativeConfiguration['routing']['routes'][number],
    model: string
  ) => void
  onRemove: (attachments: NativeChannelDraft['attachments']) => void
  onCreate?: (model: string, group: string) => void
}) {
  const { t } = useTranslation()
  const [search, setSearch] = useState('')
  const [selected, setSelected] = useState<Set<number>>(() => new Set())
  const [newModelGroup, setNewModelGroup] = useState('')
  const [probeKey, setProbeKey] = useState('')
  const [page, setPage] = useState(1)
  const [mappingModel, setMappingModel] = useState('')
  const [mappingRouteId, setMappingRouteId] = useState('')
  const mappingId = useId()
  const catalogSection = useRef<HTMLElement>(null)
  const choices = useRef<HTMLDetailsElement>(null)
  const fetchedOnOpen = useRef(false)
  const effectiveKey = (draftSecret ?? probeKey).trim()
  const catalog = useMutation({
    mutationFn: fetchDraftModels
      ? () => {
          setProbeKey('')
          return fetchDraftModels(effectiveKey)
        }
      : fetchModels,
    retry: false,
  })
  const { mutate } = catalog
  useEffect(() => {
    if (!fetchCatalogOnOpen || !fetchModels || fetchedOnOpen.current) return
    fetchedOnOpen.current = true
    mutate()
    catalogSection.current?.scrollIntoView?.({ block: 'nearest' })
  }, [fetchCatalogOnOpen, fetchModels, mutate])
  const availableModels = catalog.data ?? savedModels
  const models = useMemo(() => new Set(availableModels), [availableModels])
  const attached = useMemo(
    () =>
      new Map(
        draft?.attachments.map((item) => [item.route_id, item.upstream_model])
      ),
    [draft?.attachments]
  )
  const routesByModel = useMemo(() => {
    const index = new Map<string, typeof routes>()
    for (const route of routes) {
      const model = attached.get(route.id) ?? route.model
      const matches = index.get(model)
      if (matches) matches.push(route)
      else index.set(model, [route])
    }
    return index
  }, [attached, routes])
  const mappingRoute = routes.find(
    (route) => String(route.id) === mappingRouteId
  )
  const canMap =
    mappingRoute &&
    models.has(mappingModel) &&
    routes.some(
      (route) =>
        route.model === mappingRoute.model &&
        attached.get(route.id) !== mappingModel
    )
  const missingAttachments =
    catalog.isSuccess && models.size > 0
      ? (draft?.attachments.filter(
          (item) => !models.has(item.upstream_model)
        ) ?? [])
      : []
  const missing = new Map<string, NativeChannelDraft['attachments']>()
  for (const item of missingAttachments) {
    const matches = missing.get(item.upstream_model)
    if (matches) matches.push(item)
    else missing.set(item.upstream_model, [item])
  }
  const configuredModels = new Set(attached.values())
  const removingLastModel =
    draft?.enabled === true &&
    missingAttachments.length === draft.attachments.length
  const createGroup = groups.includes(newModelGroup)
    ? newModelGroup
    : (groups[0] ?? '')
  const available = [...new Set([...models, ...routesByModel.keys()])].filter(
    (model) => {
      const matches = routesByModel.get(model) ?? []
      return matches.length
        ? matches.some((route) => !attached.has(route.id))
        : !configuredModels.has(model)
    }
  )
  const query = search.trim().toLowerCase()
  const filtered = available.filter((model) =>
    model.toLowerCase().includes(query)
  )
  const matchingRoutes = filtered.flatMap((model) =>
    (routesByModel.get(model) ?? []).filter((route) => !attached.has(route.id))
  )
  // Carry selections across search and pagination, never across a newly added group.
  const selectedRoutes = routes.filter(
    (route) => selected.has(route.id) && !attached.has(route.id)
  )
  const selectedModels = new Set(selectedRoutes.map((route) => route.model))
  function toggleRoutes(matches: typeof routes, checked: boolean) {
    setSelected((previous) => {
      const next = new Set(previous)
      for (const route of matches) {
        if (checked) next.add(route.id)
        else next.delete(route.id)
      }
      return next
    })
  }
  const pageCount = Math.max(1, Math.ceil(filtered.length / catalogPageSize))
  const currentPage = Math.min(page, pageCount)
  const visibleModels = filtered.slice(
    (currentPage - 1) * catalogPageSize,
    currentPage * catalogPageSize
  )

  function addBindings(bindings: typeof routes) {
    if (choices.current) choices.current.open = false
    setSelected(new Set())
    onApply(bindings)
  }

  return (
    <section ref={catalogSection} className='min-w-0 scroll-mt-16 space-y-3'>
      {fetchDraftModels && draftSecret === undefined && (
        <label className='block min-w-0 space-y-2 text-sm'>
          <span>{t('API key')}</span>
          <Input
            type='password'
            autoComplete='off'
            className='min-h-11'
            disabled={disabled || catalog.isPending}
            value={probeKey}
            onChange={(event) => setProbeKey(event.target.value)}
          />
          <span className='text-muted-foreground block text-xs'>
            {t(
              'Enter an API key for this upstream to preview its model catalog.'
            )}
          </span>
        </label>
      )}
      <div className='flex min-w-0 flex-wrap items-center gap-x-4 gap-y-1'>
        {(fetchModels || fetchDraftModels) && (
          <Button
            type='button'
            variant='outline'
            className='min-h-11'
            disabled={
              disabled ||
              catalog.isPending ||
              (fetchDraftModels !== undefined && !effectiveKey)
            }
            onClick={() => {
              setPage(1)
              setMappingModel('')
              setMappingRouteId('')
              catalog.mutate()
            }}
          >
            {catalog.isPending && (
              <LoaderCircle
                aria-hidden
                className='size-4 motion-safe:animate-spin'
              />
            )}
            {catalog.isPending ? t('Loading') : t('Fetch Models')}
          </Button>
        )}
        {availableModels && (
          <p role='status' className='text-muted-foreground text-xs'>
            {t('Upstream catalog')} · {models.size}
          </p>
        )}
      </div>
      {catalog.isError && (
        <p role='alert' className='text-destructive text-sm'>
          {getServerErrorMessage(catalog.error) ?? t('Failed to load data')}
        </p>
      )}
      {missing.size > 0 && (
        <details className='min-w-0 border-t'>
          <summary className='text-destructive min-h-11 cursor-pointer py-3 text-sm font-medium'>
            {t('Models missing from the upstream catalog')} ({missing.size})
          </summary>
          <ul className='max-h-52 overflow-y-auto'>
            {[...missing].map(([model, attachments]) => {
              const labelId = `${mappingId}-missing-${attachments[0].route_id}`
              return (
                <li
                  key={model}
                  className='flex min-w-0 flex-wrap items-center justify-between gap-2 py-1'
                >
                  <span
                    id={labelId}
                    className='min-w-0 text-sm [overflow-wrap:anywhere]'
                  >
                    {model}
                  </span>
                  <Button
                    type='button'
                    variant='outline'
                    size='sm'
                    className='min-h-11'
                    aria-describedby={labelId}
                    disabled={
                      disabled ||
                      (draft?.enabled === true &&
                        draft.attachments.length === attachments.length)
                    }
                    onClick={() => onRemove(attachments)}
                  >
                    {t('Remove')}
                  </Button>
                </li>
              )
            })}
          </ul>
          {removingLastModel && (
            <p className='text-muted-foreground text-xs'>
              {t(
                'Disable the channel before removing its last configured model.'
              )}
            </p>
          )}
          {missing.size > 1 && (
            <Button
              type='button'
              variant='outline'
              className='my-2 min-h-11'
              disabled={disabled || removingLastModel}
              onClick={() => onRemove(missingAttachments)}
            >
              {t('Remove from draft')} ({missing.size})
            </Button>
          )}
        </details>
      )}
      <details ref={choices} className='group/catalog min-w-0 border-t'>
        <summary className='flex min-h-12 cursor-pointer list-none items-center justify-between gap-3 py-2 text-sm font-medium [&::-webkit-details-marker]:hidden'>
          <span>
            {t('Available models')}{' '}
            <span className='text-muted-foreground tabular-nums'>
              ({available.length})
            </span>
          </span>
          <ChevronDown
            aria-hidden='true'
            className='size-4 shrink-0 transition-transform group-open/catalog:rotate-180 motion-reduce:transition-none'
          />
        </summary>
        <section
          aria-label={t('Available models')}
          className='min-w-0 space-y-3 pb-3'
        >
          <ChannelFilter
            label={t('Search models')}
            value={search}
            onChange={(value) => {
              setSearch(value)
              setPage(1)
            }}
          />
          {onCreate &&
            groups.length > 1 &&
            visibleModels.some((model) => !routesByModel.has(model)) && (
              <label className='flex min-w-0 flex-wrap items-center gap-2 text-sm'>
                <span>{t('Select a group for new models.')}</span>
                <select
                  className='bg-muted/65 min-h-11 max-w-full min-w-0 flex-1 rounded-lg px-3 text-base md:text-sm'
                  value={createGroup}
                  disabled={disabled}
                  onChange={(event) => setNewModelGroup(event.target.value)}
                >
                  {groups.map((group) => (
                    <option key={group} value={group}>
                      {group}
                    </option>
                  ))}
                </select>
              </label>
            )}
          {onCreate &&
            !createGroup &&
            filtered.some((model) => !routesByModel.has(model)) && (
              <p className='text-muted-foreground text-xs'>
                {t('Group is required')}
              </p>
            )}
          {selectedRoutes.length > 0 ? (
            <div className='bg-primary/5 flex min-w-0 flex-wrap items-center gap-2 rounded-xl p-2'>
              <span
                className='text-primary me-auto px-1 text-sm font-medium tabular-nums'
                role='status'
              >
                {t('{{count}} selected', { count: selectedModels.size })}
              </span>
              <Button
                type='button'
                variant='ghost'
                className='min-h-11'
                disabled={disabled}
                onClick={() => setSelected(new Set())}
              >
                {t('Clear')}
              </Button>
              <Button
                type='button'
                className='min-h-11 max-w-full whitespace-normal'
                disabled={disabled}
                onClick={() => addBindings(selectedRoutes)}
              >
                {t('Add selected models')}
              </Button>
            </div>
          ) : (
            matchingRoutes.length > 0 && (
              <Button
                type='button'
                className='min-h-11 max-w-full whitespace-normal'
                variant='outline'
                disabled={disabled}
                onClick={() => addBindings(matchingRoutes)}
              >
                {t('Add matching bindings ({{count}})', {
                  count: matchingRoutes.length,
                })}
              </Button>
            )
          )}
          {draft && models.size > 0 && routes.length > 0 && (
            <details className='border-border rounded-md border p-3'>
              <summary className='min-h-8 cursor-pointer text-sm font-medium'>
                {t('Model Mapping')}
              </summary>
              <fieldset
                disabled={disabled || catalog.isPending}
                className='space-y-2'
              >
                <label htmlFor={`${mappingId}-upstream`} className='text-sm'>
                  {t('Upstream model')}
                </label>
                <Combobox
                  id={`${mappingId}-upstream`}
                  aria-label={t('Upstream model')}
                  placeholder={t('Search models')}
                  emptyText={t('No models found')}
                  maxVisibleOptions={catalogPageSize}
                  options={[...models].map((model) => ({
                    value: model,
                    label: model,
                  }))}
                  value={mappingModel}
                  onValueChange={(model) => setMappingModel(model ?? '')}
                />
                <label htmlFor={`${mappingId}-route`} className='text-sm'>
                  {t('Model name')}
                </label>
                <Combobox
                  id={`${mappingId}-route`}
                  aria-label={t('Model name')}
                  placeholder={t('Search models')}
                  emptyText={t('No models found')}
                  maxVisibleOptions={catalogPageSize}
                  options={[
                    ...new Map(
                      routes.map((route) => [route.model, route])
                    ).values(),
                  ].map((route) => ({
                    value: String(route.id),
                    label: route.model,
                  }))}
                  value={mappingRouteId}
                  onValueChange={(id) => setMappingRouteId(id ?? '')}
                />
                <Button
                  type='button'
                  variant='outline'
                  disabled={!canMap || disabled}
                  onClick={() => {
                    if (!canMap) return
                    onMap(mappingRoute, mappingModel)
                    setMappingRouteId('')
                    setMappingModel('')
                  }}
                >
                  {t('Confirm')}
                </Button>
              </fieldset>
            </details>
          )}
          {filtered.length > 0 ? (
            <ul
              key={`${currentPage}:${query}`}
              className='bg-muted/40 max-h-72 divide-y overflow-y-auto overscroll-contain rounded-xl px-3'
            >
              {visibleModels.map((model, index) => {
                const matches = (routesByModel.get(model) ?? []).filter(
                  (route) => !attached.has(route.id)
                )
                return (
                  <li
                    key={model}
                    className='flex min-w-0 items-center gap-3 py-1.5'
                  >
                    <span
                      id={`${mappingId}-model-${index}`}
                      className='min-w-0 flex-1 font-mono text-sm [overflow-wrap:anywhere]'
                    >
                      {model}
                    </span>
                    {matches.length > 0 && (
                      <div className='order-first flex min-h-11 items-center ps-1'>
                        <Checkbox
                          aria-label={t('Select model {{model}}', { model })}
                          checked={matches.every((route) =>
                            selected.has(route.id)
                          )}
                          indeterminate={
                            matches.some((route) => selected.has(route.id)) &&
                            !matches.every((route) => selected.has(route.id))
                          }
                          disabled={disabled}
                          onCheckedChange={(checked) =>
                            toggleRoutes(matches, checked === true)
                          }
                        />
                      </div>
                    )}
                    {matches.length > 0 && !selectedRoutes.length && (
                      <Button
                        aria-describedby={`${mappingId}-model-${index}`}
                        type='button'
                        variant='outline'
                        size='sm'
                        className='min-h-11'
                        disabled={disabled}
                        onClick={() => addBindings(matches)}
                      >
                        {t('Add')}
                      </Button>
                    )}
                    {onCreate && matches.length === 0 && (
                      <Button
                        type='button'
                        variant='ghost'
                        aria-describedby={`${mappingId}-model-${index}`}
                        className='min-h-11 max-w-[50%] whitespace-normal'
                        disabled={disabled || !createGroup}
                        onClick={() => onCreate(model, createGroup)}
                      >
                        {t('Add Model')}
                      </Button>
                    )}
                  </li>
                )
              })}
            </ul>
          ) : (
            <p className='text-muted-foreground text-sm'>
              {t('No models found')}
            </p>
          )}
          {pageCount > 1 && (
            <div className='flex flex-wrap items-center justify-between gap-2'>
              <p role='status' className='text-muted-foreground text-sm'>
                {t('Page {{current}} of {{total}}', {
                  current: currentPage,
                  total: pageCount,
                })}
              </p>
              <div className='flex flex-wrap gap-2'>
                <Button
                  type='button'
                  variant='outline'
                  size='sm'
                  className='min-h-11'
                  disabled={currentPage === 1}
                  onClick={() => setPage(currentPage - 1)}
                >
                  {t('Previous page')}
                </Button>
                <Button
                  type='button'
                  variant='outline'
                  size='sm'
                  className='min-h-11'
                  disabled={currentPage === pageCount}
                  onClick={() => setPage(currentPage + 1)}
                >
                  {t('Next page')}
                </Button>
              </div>
            </div>
          )}
        </section>
      </details>
    </section>
  )
}

/** Common edits share the exact draft and CAS version with the advanced editor. */
export function NativeChannelFields({
  document,
  configuration,
  disabled,
  credential,
  fetchCatalogOnOpen,
  fetchModels,
  fetchDraftModels,
  draftSecret,
  onCreateModel,
  onChange,
}: {
  document: string
  configuration: NativeConfiguration
  disabled: boolean
  credential?: ReactNode
  fetchCatalogOnOpen?: boolean
  fetchModels?: () => Promise<string[]>
  fetchDraftModels?: (input: {
    endpoint: string
    protocol: string
    secret: string
  }) => Promise<string[]>
  draftSecret?: string
  onCreateModel?: (model: string, group: string) => void
  onChange: (document: string) => void
}) {
  const { t } = useTranslation()
  const modelFields = useRef<HTMLDetailsElement>(null)
  const prefix = useId()
  const [groupQuery, setGroupQuery] = useState('')
  function editModelBindings() {
    if (!modelFields.current) return
    modelFields.current.open = true
    modelFields.current.scrollIntoView?.({ block: 'start' })
    modelFields.current.querySelector('summary')?.focus({ preventScroll: true })
  }
  let draft: Record<string, unknown>
  try {
    draft = parseNativeDocument(document)
  } catch {
    // Keep invalid advanced input intact so the operator can correct it.
    return null
  }
  function change(key: string, value: string | boolean) {
    const updates: Record<string, string | boolean> = { [key]: value }
    if (key === 'protocol' && typeof value === 'string') {
      const endpoint = presetProtocolEndpoint(
        provider,
        draft.protocol,
        draft.endpoint,
        value
      )
      if (endpoint) updates.endpoint = endpoint
    }
    const next = { ...draft, ...updates }
    if (
      (key === 'endpoint' || key === 'protocol') &&
      Array.isArray(draft.contexts)
    ) {
      next.contexts = draft.contexts.map((context) =>
        updateNativeContextDestination(context, updates)
      )
    }
    onChange(stringifyNativeDocument(next, 2))
  }
  const savedChannel = configuration.routing.upstreams.find(
    (channel) => channel.id === draft.id
  )
  const catalogMatchesDraft =
    savedChannel &&
    savedChannel.endpoint === draft.endpoint &&
    savedChannel.protocol === draft.protocol
  const savedModels =
    savedChannel && configuration.bindings.discoveries[savedChannel.id]?.models
  const presets = configuration.provider_presets ?? []
  const provider = resolveNativeProvider(
    configuration,
    draft.provider,
    draft.protocol,
    draft.endpoint
  )
  const attachmentModels = Array.isArray(draft.attachments)
    ? draft.attachments
        .map((target) => target?.upstream_model)
        .filter(
          (model): model is string => typeof model === 'string' && !!model
        )
    : []
  const detection = detectUpstreamApi(configuration, {
    endpoint: draft.endpoint,
    provider: draft.provider,
    id: draft.id,
    models: attachmentModels,
  })
  const draftEndpoint = typeof draft.endpoint === 'string' ? draft.endpoint : ''
  const draftProtocol = typeof draft.protocol === 'string' ? draft.protocol : ''
  const operations = configuration.generation_protocols?.find(
    (item) => item.protocol === draftProtocol
  )?.operations
  const generation =
    operations && nativeGenerationPreview(draftEndpoint, operations)
  const previewDraftCatalog =
    !catalogMatchesDraft &&
    fetchDraftModels &&
    draftEndpoint &&
    draftProtocol &&
    (!operations || (generation && !generation.suggestedBase))
      ? (secret: string) =>
          fetchDraftModels({
            endpoint: draftEndpoint,
            protocol: draftProtocol,
            secret,
          })
      : undefined
  function applyDetection() {
    if (!('protocol' in detection)) return
    const fields = {
      protocol: detection.protocol,
      endpoint: detection.endpoint,
    }
    const contexts = Array.isArray(draft.contexts)
      ? draft.contexts.map((context) =>
          updateNativeContextDestination(context, fields)
        )
      : draft.contexts
    onChange(stringifyNativeDocument({ ...draft, ...fields, contexts }, 2))
  }
  function selectProvider(id: string | null) {
    const preset = presets.find((item) => item.id === id)
    if (!preset) return
    const next: Record<string, unknown> = { ...draft, provider: preset.id }
    if (
      !configuration.routing.upstreams.some((item) => item.id === draft.id) &&
      preset.id !== 'custom'
    ) {
      const detected = detectUpstreamApi(configuration, {
        endpoint: preset.endpoint,
        provider: preset.id,
        models: [],
      })
      const defaults = {
        protocol: detected.source === 'ambiguous' ? '' : preset.protocol,
        endpoint: preset.endpoint || draft.endpoint,
      }
      Object.assign(next, defaults)
      if (Array.isArray(draft.contexts)) {
        next.contexts = draft.contexts.map((context) =>
          updateNativeContextDestination(context, defaults)
        )
      }
    }
    onChange(stringifyNativeDocument(next, 2))
  }
  const enabledField = (
    <label className='flex min-h-11 w-fit cursor-pointer items-center gap-3 self-end text-sm @min-[40rem]/routing:justify-self-end'>
      <Checkbox
        checked={draft.enabled === true}
        disabled={disabled}
        onCheckedChange={(checked) => change('enabled', checked === true)}
      />
      {t('Enabled')}
    </label>
  )
  const channel = readChannelDraft(document)
  const groups = channel?.groups ?? []
  const selectedGroups = new Set(groups)
  const searchableGroups = configuration.routing.groups.length > 7
  const visibleGroups = searchableGroups
    ? configuration.routing.groups.filter(({ name }) =>
        name.toLowerCase().includes(groupQuery.trim().toLowerCase())
      )
    : configuration.routing.groups
  const routes = configuration.routing.routes.filter((route) =>
    selectedGroups.has(route.group)
  )
  const changeRouting = (
    field: 'priority' | 'weight',
    input: HTMLInputElement
  ) => {
    if (input.value !== '' && !input.validity.valid) return
    if (input.value === '') {
      onChange(stringifyNativeDocument({ ...draft, [field]: '' }, 2))
      return
    }
    onChange(
      stringifyNativeDocument({ ...draft, [field]: input.valueAsNumber }, 2)
    )
  }
  const routingFields = (
    <fieldset className='min-w-0 space-y-3' disabled={disabled}>
      <legend className='flex w-full flex-wrap items-center justify-between gap-2 text-sm font-medium'>
        {t('Groups *')}
        {groups.length ? (
          <span className='text-muted-foreground text-xs font-normal tabular-nums'>
            {t('{{count}} selected', { count: groups.length })}
          </span>
        ) : (
          <span className='text-destructive text-xs'>
            {t('Group is required')}
          </span>
        )}
      </legend>
      {searchableGroups && (
        <ChannelFilter
          label={t('Search groups')}
          value={groupQuery}
          onChange={setGroupQuery}
        />
      )}
      {searchableGroups && !visibleGroups.length && (
        <p role='status' className='text-muted-foreground text-sm'>
          {t('No results found')}
        </p>
      )}
      <div className='flex max-h-56 flex-wrap gap-2 overflow-y-auto p-0.5'>
        {visibleGroups.map(({ name }) => (
          <div
            key={name}
            data-selected={selectedGroups.has(name) || undefined}
            className='bg-muted/60 data-selected:bg-primary/10 data-selected:text-primary hover:bg-muted relative flex min-h-11 min-w-0 cursor-pointer items-center gap-2 rounded-lg px-3 py-2 text-sm transition-colors motion-reduce:transition-none'
          >
            <Checkbox
              className='static after:inset-0'
              aria-label={name}
              disabled={disabled}
              checked={selectedGroups.has(name)}
              onCheckedChange={(checked) =>
                onChange(
                  stringifyNativeDocument(
                    {
                      ...draft,
                      groups: checked
                        ? [...groups, name]
                        : groups.filter((group) => group !== name),
                    },
                    2
                  )
                )
              }
            />
            <span className='pointer-events-none min-w-0 [overflow-wrap:anywhere]'>
              {name}
            </span>
          </div>
        ))}
      </div>
      <div className='grid min-w-0 grid-cols-2 gap-4'>
        {(
          [
            ['priority', t('Priority'), 65_535],
            ['weight', t('Weight'), 4_294_967_295],
          ] as const
        ).map(([field, label, max]) => (
          <label key={field} className='block min-w-0 space-y-2 text-sm'>
            <span>{label}</span>
            <Input
              className='min-h-11 tabular-nums'
              type='number'
              min={0}
              max={max}
              step={1}
              placeholder={t('Mixed values')}
              required={channel?.[field] === ''}
              value={
                channel?.[field] ??
                commonChannelTargetValue(channel?.attachments ?? [], field) ??
                ''
              }
              onChange={(event) => changeRouting(field, event.currentTarget)}
            />
          </label>
        ))}
      </div>
    </fieldset>
  )
  const connectionFields = (
    <>
      <label className='block min-w-0 space-y-2'>
        <span className='text-sm font-medium'>{t('Upstream API')}</span>
        <select
          aria-label={t('Upstream API')}
          value={typeof draft.protocol === 'string' ? draft.protocol : ''}
          required
          disabled={disabled}
          className='bg-muted/65 focus-visible:border-ring focus-visible:ring-ring/30 block min-h-11 w-full rounded-lg border border-transparent px-3 text-base outline-none focus-visible:ring-3 md:text-sm'
          onChange={(event) => change('protocol', event.target.value)}
        >
          <option value='' disabled>
            {t('Select the upstream API')}
          </option>
          {nativeProtocols.map((protocol) => (
            <option key={protocol} value={protocol}>
              {nativeProtocolLabel(protocol, t)}
            </option>
          ))}
        </select>
      </label>
      <label className='block min-w-0 space-y-2'>
        <span className='text-sm font-medium'>{t('Base URL')}</span>
        <Input
          type='url'
          className='min-h-11 font-mono'
          spellCheck={false}
          autoCapitalize='none'
          value={draftEndpoint}
          required
          disabled={disabled}
          onChange={(event) => change('endpoint', event.target.value)}
        />
      </label>
      {generation && generation.urls.length > 0 && (
        <dl className='bg-muted/40 min-w-0 space-y-2 rounded-lg p-3 text-sm @min-[40rem]/routing:col-span-2'>
          {generation.urls.map(({ stream, url }) => (
            <div key={url} className='min-w-0 space-y-1'>
              <dt className='text-muted-foreground'>
                {generation.urls.length === 1
                  ? t('Upstream request URL')
                  : stream
                    ? t('Streaming')
                    : t('Non-streaming')}
              </dt>
              <dd className='font-mono text-xs [overflow-wrap:anywhere]'>
                {url}
              </dd>
            </div>
          ))}
        </dl>
      )}
      <div
        className='text-muted-foreground space-y-1 text-xs @min-[40rem]/routing:col-span-2'
        aria-live='polite'
      >
        {'protocol' in detection ? (
          <>
            <p>
              {detection.source === 'operation'
                ? t('API identified from the operation URL: {{api}}.', {
                    api: nativeProtocolLabel(detection.protocol, t),
                  })
                : detection.source === 'model'
                  ? t(
                      'Published targets for these models use {{api}} on this endpoint.',
                      { api: nativeProtocolLabel(detection.protocol, t) }
                    )
                  : t('This endpoint’s supplier preset suggests {{api}}.', {
                      api: nativeProtocolLabel(detection.protocol, t),
                    })}
            </p>
            {(detection.protocol !== draft.protocol ||
              detection.endpoint !== draft.endpoint) && (
              <Button
                type='button'
                size='sm'
                variant='outline'
                disabled={disabled}
                onClick={applyDetection}
              >
                {t('Use detected API and base URL')}
              </Button>
            )}
          </>
        ) : (
          <p>
            {detection.source === 'ambiguous'
              ? t(
                  'This endpoint can serve multiple APIs. Choose the API for the models bound to this channel.'
                )
              : t(
                  'The endpoint does not identify an API. Select it from the supplier’s API documentation.'
                )}
          </p>
        )}
      </div>
      {credential}
      {presets.length > 0 && (
        <>
          <div className='space-y-2'>
            <span className='text-sm font-medium'>
              {t('Upstream supplier')}
            </span>
            <Select
              value={provider?.id ?? 'custom'}
              disabled={disabled}
              onValueChange={selectProvider}
            >
              <SelectTrigger
                aria-label={t('Upstream supplier')}
                className='min-h-11 w-full'
              >
                <SelectValue>
                  <NativeProviderLogo icon={provider?.icon} />
                  {provider?.id === 'custom' ? t('Custom') : provider?.label}
                </SelectValue>
              </SelectTrigger>
              <SelectContent alignItemWithTrigger={false}>
                {presets.map((preset) => (
                  <SelectItem
                    key={preset.id}
                    value={preset.id}
                    label={preset.label}
                  >
                    <span className='flex items-center gap-2'>
                      <NativeProviderLogo icon={preset.icon} />
                      {preset.id === 'custom' ? t('Custom') : preset.label}
                    </span>
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <label className='block min-w-0 space-y-2'>
            <span className='text-sm font-medium'>{t('Internal notes')}</span>
            <Input
              className='min-h-11'
              maxLength={4096}
              disabled={disabled}
              value={typeof draft.note === 'string' ? draft.note : ''}
              onChange={(event) => change('note', event.target.value)}
            />
          </label>
        </>
      )}
    </>
  )
  const sectionHeading = 'text-base font-semibold'
  return (
    <div className='[&_input:user-invalid]:border-destructive [&_select:user-invalid]:border-destructive min-w-0 space-y-5 [&_button]:scroll-mt-14 [&_input]:scroll-mt-20 [&_select]:scroll-mt-20 [&_summary]:scroll-mt-14'>
      <ChannelSectionNav prefix={prefix} />
      <section
        id={prefix + 0}
        tabIndex={-1}
        className='min-w-0 scroll-mt-16 space-y-4 outline-none'
        aria-label={t('Basic Information')}
      >
        <h4 className={sectionHeading}>{t('Basic Information')}</h4>
        <div className='grid min-w-0 gap-x-5 gap-y-2 @min-[25rem]/routing:grid-cols-[1fr_auto]'>
          <label className='block min-w-0 space-y-2'>
            <span className='text-sm font-medium'>{t('Name')}</span>
            <Input
              className='min-h-11'
              value={typeof draft.name === 'string' ? draft.name : ''}
              required
              disabled={disabled}
              onChange={(event) => change('name', event.target.value)}
            />
          </label>
          {enabledField}
        </div>
      </section>
      <section
        id={prefix + 1}
        tabIndex={-1}
        className='min-w-0 scroll-mt-12 space-y-4 border-t pt-5 outline-none'
        aria-label={t('Connection')}
      >
        <h4 className={sectionHeading}>{t('Connection')}</h4>
        <div className='grid min-w-0 gap-x-5 gap-y-4 @min-[40rem]/routing:grid-cols-2'>
          {connectionFields}
        </div>
      </section>
      <section
        id={prefix + 2}
        tabIndex={-1}
        className='min-w-0 scroll-mt-12 space-y-4 border-t pt-5 outline-none'
        aria-label={t('Routing')}
      >
        <h4 className={sectionHeading}>{t('Routing')}</h4>
        {routingFields}
      </section>
      <section
        id={prefix + 3}
        tabIndex={-1}
        className='min-w-0 scroll-mt-12 space-y-3 border-t pt-5 outline-none'
        aria-label={t('Models')}
      >
        <h4 className={sectionHeading}>{t('Models')}</h4>
        {!catalogMatchesDraft && !previewDraftCatalog && (
          <p className='text-muted-foreground text-sm'>
            {t('Save the channel before fetching its upstream models.')}
          </p>
        )}
        {(savedChannel || previewDraftCatalog) && (
          <ChannelModelCatalog
            key={JSON.stringify([draft.id, draft.protocol, draft.endpoint])}
            disabled={disabled}
            fetchModels={catalogMatchesDraft ? fetchModels : undefined}
            fetchDraftModels={previewDraftCatalog}
            draftSecret={draftSecret}
            fetchCatalogOnOpen={!!catalogMatchesDraft && fetchCatalogOnOpen}
            savedModels={catalogMatchesDraft ? savedModels : undefined}
            routes={routes}
            groups={groups}
            draft={channel}
            onCreate={onCreateModel}
            onMap={(route, model) => {
              const current = channel
              if (!current) return
              const matches = routes.filter(
                (item) => item.model === route.model
              )
              const next = matches.reduce(
                (next, item) =>
                  updateChannelAttachment(
                    toggleChannelAttachment(next, item, true, configuration),
                    item.id,
                    { upstream_model: model },
                    configuration.bindings.contexts
                  ),
                current
              )
              onChange(stringifyNativeDocument(next, 2))
              editModelBindings()
            }}
            onRemove={(attachments) => {
              const current = channel
              if (!current) return
              onChange(
                stringifyNativeDocument(
                  attachments.reduce(
                    (next, item) =>
                      toggleChannelAttachment(
                        next,
                        {
                          id: item.route_id,
                          model: item.upstream_model,
                          speeds: item.speeds,
                        },
                        false
                      ),
                    current
                  ),
                  2
                )
              )
              editModelBindings()
            }}
            onApply={(routes) => {
              const current = channel
              if (!current) return
              onChange(
                stringifyNativeDocument(
                  routes.reduce(
                    (next, route) =>
                      toggleChannelAttachment(next, route, true, configuration),
                    current
                  ),
                  2
                )
              )
              editModelBindings()
            }}
          />
        )}
        <NativeChannelModelsFields
          ref={modelFields}
          configuredOnly={!!savedChannel}
          draft={channel}
          configuration={configuration}
          disabled={disabled}
          onChange={onChange}
        />
      </section>
    </div>
  )
}
