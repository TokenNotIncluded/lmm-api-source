/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */

import { useEffect, useRef, useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useNavigate } from '@tanstack/react-router'
import { ArrowUpRight, Check, ChevronDown, Copy, Loader2, Search } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import {
  DevRelApiError,
  fetchDevRelDirectory,
  fetchDevRelUser,
  isDevRelSnapshotChanged,
  retryDevRelQuery,
} from './api'
import { registerDevRelTranslations, type DevRelMessages } from './i18n'
import {
  devRelDraft,
  devRelFilterKey,
  devRelFilters,
  devRelPageCursor,
  formatDevRelMetric,
  isDevRelDate,
  nextDevRelPage,
  parseDevRelSearch,
  safeDevRelUrl,
  validateDevRelDraft,
  validateDevRelSearch,
  type DevRelDraft,
  type DevRelFilterName,
  type DevRelProfileStatus,
  type DevRelSearch,
  type DevRelUser,
  type DevRelValidationIssue,
} from './model'

export { parseDevRelSearch } from './model'
export type { DevRelSearch } from './model'

function formatDate(value: string | null | undefined, locale: string): string {
  if (!value) return '—'
  const date = new Date(value)
  if (!Number.isFinite(date.getTime())) return '—'
  try {
    return new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short' }).format(date)
  } catch {
    return new Intl.DateTimeFormat('en', { dateStyle: 'medium', timeStyle: 'short' }).format(date)
  }
}

function Loading({ label }: { label: string }) {
  return (
    <div className='flex min-h-32 items-center justify-center gap-2 text-sm text-muted-foreground' role='status'>
      <Loader2 className='size-4 animate-spin' aria-hidden='true' />
      {label}
    </div>
  )
}

function RequestError({ title, error, onRetry }: { title: string; error: unknown; onRetry: () => void }) {
  const { t } = useTranslation('devrel')
  return (
    <div className='flex flex-wrap items-start justify-between gap-4 py-6' role='alert'>
      <div className='min-w-0 space-y-1'>
        <p className='text-sm font-medium'>{title}</p>
        {error instanceof DevRelApiError && <p className='max-w-2xl break-words text-sm text-muted-foreground'>{error.message}</p>}
      </div>
      <Button type='button' variant='outline' onClick={onRetry}>{t('Retry')}</Button>
    </div>
  )
}

const filterFields: { key: DevRelFilterName; label: keyof DevRelMessages; numeric?: boolean; date?: boolean }[] = [
  { key: 'login', label: 'Username' },
  { key: 'company', label: 'Company' },
  { key: 'location', label: 'Location' },
  { key: 'min_followers', label: 'Minimum followers', numeric: true },
  { key: 'max_followers', label: 'Maximum followers', numeric: true },
  { key: 'min_repos', label: 'Minimum public repositories', numeric: true },
  { key: 'max_repos', label: 'Maximum public repositories', numeric: true },
  { key: 'created_from', label: 'Created on or after', date: true },
  { key: 'created_to', label: 'Created on or before', date: true },
]

const profileStatusLabels: Record<DevRelProfileStatus, keyof DevRelMessages> = {
  ready: 'Synced',
  pending: 'Pending sync',
  unavailable: 'Unavailable',
}

const validationLabels: Record<DevRelValidationIssue, keyof DevRelMessages> = {
  invalidNumber: 'Enter a whole number of zero or greater.',
  invalidDate: 'Enter a valid date in YYYY-MM-DD format.',
  invalidNumberRange: 'A minimum cannot be greater than its maximum.',
  invalidDateRange: 'The start date cannot be later than the end date.',
  invalidSelection: 'Choose one of the available account types or sync states.',
  invalidPage: 'This page cursor is invalid. Return to the first batch.',
  invalidUser: 'The profile ID must be a positive whole number.',
}

function ProfileRow({ user, onOpen }: { user: DevRelUser; onOpen: () => void }) {
  const { t, i18n } = useTranslation('devrel')
  const { github, meta } = user
  const avatar = safeDevRelUrl(github.avatar_url)
  const githubUrl = safeDevRelUrl(github.html_url)
  return (
    <article className='flex min-w-0 gap-4 border-b border-border/50 py-6'>
      {avatar
        ? <img className='size-10 shrink-0 rounded-full bg-muted object-cover' src={avatar} alt='' loading='lazy' referrerPolicy='no-referrer' />
        : <div className='flex size-10 shrink-0 items-center justify-center rounded-full bg-muted text-sm font-medium' aria-hidden='true'>{github.login.slice(0, 1).toUpperCase()}</div>}
      <div className='min-w-0 flex-1'>
        <div className='flex items-start justify-between gap-2'>
          <button className='min-w-0 rounded-sm text-left outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring' type='button' onClick={onOpen}>
            <span className='block truncate font-medium'>{github.name || github.login}</span>
            <span className='block truncate text-sm text-muted-foreground'>@{github.login}</span>
          </button>
          {githubUrl && (
            <a className='inline-flex size-8 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring' href={githubUrl} target='_blank' rel='noopener noreferrer' aria-label={t('Open {{login}} on GitHub', { login: github.login })}>
              <ArrowUpRight className='size-4' aria-hidden='true' />
            </a>
          )}
        </div>
        {github.bio && <p className='mt-3 line-clamp-2 break-words text-sm leading-relaxed'>{github.bio}</p>}
        {(github.company || github.location) && (
          <p className='mt-2 truncate text-sm text-muted-foreground'>{[github.company, github.location].filter(Boolean).join(' · ')}</p>
        )}
        <dl className='mt-3 flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted-foreground'>
          <div className='flex gap-1.5'><dt>{t('Followers')}</dt><dd className='font-medium tabular-nums text-foreground'>{formatDevRelMetric(github.followers, i18n.language)}</dd></div>
          <div className='flex gap-1.5'><dt>{t('Public repositories')}</dt><dd className='font-medium tabular-nums text-foreground'>{formatDevRelMetric(github.public_repos, i18n.language)}</dd></div>
        </dl>
        <div className='mt-3 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground'>
          <span>{t(profileStatusLabels[meta.status])}</span>
          {meta.checked_at && <span>{t('Checked {{date}}', { date: formatDate(meta.checked_at, i18n.language) })}</span>}
        </div>
      </div>
    </article>
  )
}

function ProfileDetails({ user }: { user: DevRelUser }) {
  const { t, i18n } = useTranslation('devrel')
  const [copyState, setCopyState] = useState<'idle' | 'copied' | 'failed'>('idle')
  const { github, meta } = user
  const githubUrl = safeDevRelUrl(github.html_url)
  const websiteUrl = safeDevRelUrl(github.blog)
  const sourceUrl = safeDevRelUrl(meta.source_url)
  const json = JSON.stringify(user, null, 2)
  const copyJson = async () => {
    try {
      await navigator.clipboard.writeText(json)
      setCopyState('copied')
    } catch {
      setCopyState('failed')
    }
  }
  const accountType = github.type === 'User' ? t('User')
    : github.type === 'Organization' ? t('Organization')
      : github.type === 'Bot' ? t('Bot') : github.type
  const fields: [string, string][] = [
    [t('GitHub ID'), String(github.id)],
    [t('Account type'), accountType],
    [t('Company'), github.company || '—'],
    [t('Location'), github.location || '—'],
    [t('Followers'), formatDevRelMetric(github.followers, i18n.language)],
    [t('Following'), formatDevRelMetric(github.following, i18n.language)],
    [t('Public repositories'), formatDevRelMetric(github.public_repos, i18n.language)],
    [t('Public gists'), formatDevRelMetric(github.public_gists, i18n.language)],
    [t('Account created'), formatDate(github.created_at, i18n.language)],
    [t('Profile updated'), formatDate(github.updated_at, i18n.language)],
    [t('Last checked'), formatDate(meta.checked_at, i18n.language)],
    [t('Metadata fetched'), formatDate(meta.fetched_at, i18n.language)],
  ]
  return (
    <div className='space-y-6'>
      <div className='space-y-2'>
        <p className='text-sm text-muted-foreground'>@{github.login} · {t(profileStatusLabels[meta.status])}</p>
        {github.bio && <p className='whitespace-pre-wrap break-words text-sm leading-relaxed'>{github.bio}</p>}
        {meta.status === 'pending' && <p className='text-sm text-muted-foreground'>{t('Profile metadata is awaiting sync. Missing values are unknown.')}</p>}
        {meta.status === 'unavailable' && <p className='text-sm text-muted-foreground'>{t('This profile was unavailable at its last check.')}</p>}
        <div className='flex flex-wrap gap-4 pt-1 text-sm'>
          {githubUrl && <a className='inline-flex items-center gap-1 underline underline-offset-4' href={githubUrl} target='_blank' rel='noopener noreferrer'>GitHub <ArrowUpRight className='size-3.5' aria-hidden='true' /></a>}
          {websiteUrl && <a className='inline-flex items-center gap-1 underline underline-offset-4' href={websiteUrl} target='_blank' rel='noopener noreferrer'>{t('Website')} <ArrowUpRight className='size-3.5' aria-hidden='true' /></a>}
          {sourceUrl && <a className='inline-flex items-center gap-1 underline underline-offset-4' href={sourceUrl} target='_blank' rel='noopener noreferrer'>{t('Data source')} <ArrowUpRight className='size-3.5' aria-hidden='true' /></a>}
        </div>
        {github.blog && !websiteUrl && <p className='break-all text-sm text-muted-foreground'>{t('Website')}: {github.blog}</p>}
      </div>
      <dl className='grid grid-cols-1 gap-x-8 gap-y-4 sm:grid-cols-2'>
        {fields.map(([label, value]) => (
          <div key={label} className='min-w-0 space-y-1'>
            <dt className='text-xs text-muted-foreground'>{label}</dt>
            <dd className='break-words text-sm tabular-nums'>{value}</dd>
          </div>
        ))}
      </dl>
      <details className='border-t border-border/50 pt-4'>
        <summary className='cursor-pointer text-sm font-medium'>{t('Original JSON')}</summary>
        <div className='mt-3 flex items-center justify-end gap-2'>
          {copyState === 'failed' && <p className='text-xs text-muted-foreground' role='status'>{t('Copy failed. You can select the JSON below.')}</p>}
          <Button type='button' size='sm' variant='ghost' onClick={() => void copyJson()}>
            {copyState === 'copied' ? <Check className='size-4' aria-hidden='true' /> : <Copy className='size-4' aria-hidden='true' />}
            {copyState === 'copied' ? t('Copied') : t('Copy JSON')}
          </Button>
        </div>
        <pre className='mt-2 max-h-80 overflow-auto rounded-md bg-muted/50 p-4 text-xs leading-relaxed' tabIndex={0}>{json}</pre>
      </details>
    </div>
  )
}

export function DevRelDirectory({ search }: { search: DevRelSearch }) {
  registerDevRelTranslations()
  const { t, i18n } = useTranslation('devrel')
  const navigate = useNavigate()
  const queryClient = useQueryClient()
  const [draft, setDraft] = useState<DevRelDraft>(() => devRelDraft(search))
  const [formIssue, setFormIssue] = useState<DevRelValidationIssue>()
  const [snapshotNotice, setSnapshotNotice] = useState(false)
  const handledSnapshot = useRef<unknown>(null)
  const filters = devRelFilters(search)
  const appliedFilterKey = devRelFilterKey(search)
  const urlIssue = validateDevRelSearch(search)
  const pageCursor = devRelPageCursor(search)
  const query = useQuery({
    queryKey: ['devrel', 'directory', filters, search.after, search.generation],
    queryFn: ({ signal }) => fetchDevRelDirectory(filters, pageCursor, signal),
    enabled: !urlIssue,
    placeholderData: () => undefined,
    retry: retryDevRelQuery,
    staleTime: 60_000,
  })
  const page = urlIssue ? undefined : query.data
  const selectedId = typeof search.user === 'number' && search.user > 0 ? search.user : undefined
  const detail = useQuery({
    queryKey: ['devrel', 'profile', selectedId],
    queryFn: ({ signal }) => fetchDevRelUser(selectedId!, signal),
    enabled: selectedId !== undefined,
    placeholderData: () => undefined,
    retry: retryDevRelQuery,
    staleTime: 60_000,
  })

  useEffect(() => {
    setDraft(devRelDraft(parseDevRelSearch(JSON.parse(appliedFilterKey))))
    setFormIssue(undefined)
  }, [appliedFilterKey])

  useEffect(() => {
    if (!isDevRelSnapshotChanged(query.error) || handledSnapshot.current === query.error) return
    if (search.after === undefined && search.generation === undefined) return
    handledSnapshot.current = query.error
    setSnapshotNotice(true)
    queryClient.removeQueries({
      queryKey: ['devrel', 'directory', devRelFilters(search), undefined, undefined],
      exact: true,
    })
    void navigate({ to: '/devrel', search: devRelFilters(search), replace: true })
  }, [query.error, search, navigate, queryClient])

  function go(next: DevRelSearch) {
    void navigate({ to: '/devrel', search: next })
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const issue = validateDevRelDraft(draft)
    setFormIssue(issue)
    if (issue) return
    setSnapshotNotice(false)
    go(parseDevRelSearch(draft))
  }

  function clear() {
    setDraft(devRelDraft({}))
    setFormIssue(undefined)
    setSnapshotNotice(false)
    go({})
  }

  function updateDraft(name: DevRelFilterName, value: string) {
    setDraft((previous) => ({ ...previous, [name]: value }))
    setFormIssue(undefined)
  }

  const issue = formIssue || urlIssue
  const next = page ? nextDevRelPage(page) : undefined
  const isLaterBatch = search.after !== undefined || search.generation !== undefined
  const advancedCount = Object.entries(filters).filter(([key, value]) => key !== 'q' && value !== undefined).length
  const selectClass = 'h-11 w-full rounded-md border border-input bg-background px-3 text-sm shadow-xs outline-none focus-visible:ring-2 focus-visible:ring-ring'

  return (
    <main className='min-h-0 flex-1 overflow-y-auto'>
      <div className='mx-auto w-full max-w-6xl space-y-8 px-4 py-8 sm:px-8 sm:py-10'>
        <header className='space-y-2'>
          <h1 className='text-2xl font-semibold tracking-tight'>{t('DevRel')}</h1>
          <p className='text-sm leading-relaxed text-muted-foreground'>{t('Find GitHub accounts using public profile data.')}</p>
        </header>

        <form className='space-y-4' onSubmit={submit} noValidate>
          <div className='flex flex-col gap-3 sm:flex-row'>
            <div className='relative flex-1'>
              <label className='sr-only' htmlFor='devrel-q'>{t('Search profiles')}</label>
              <Search className='pointer-events-none absolute top-3.5 left-3.5 size-4 text-muted-foreground' aria-hidden='true' />
              <Input id='devrel-q' className='h-11 pl-10' type='search' value={draft.q} placeholder={t('Name, username, company, or bio')} onChange={(event) => updateDraft('q', event.target.value)} autoComplete='off' />
            </div>
            <div className='flex gap-2'>
              <Button className='h-11 flex-1 sm:flex-none' type='submit'>{t('Search')}</Button>
              <Button className='h-11 flex-1 sm:flex-none' type='button' variant='ghost' onClick={clear}>{t('Clear filters')}</Button>
            </div>
          </div>
          <details className='group'>
            <summary className='inline-flex min-h-9 cursor-pointer list-none items-center gap-2 text-sm text-muted-foreground hover:text-foreground [&::-webkit-details-marker]:hidden'>
              <ChevronDown className='size-4 transition-transform group-open:rotate-180' aria-hidden='true' />
              {t('Advanced filters')}
              {advancedCount > 0 && <span className='tabular-nums'>({advancedCount})</span>}
            </summary>
            <div className='grid grid-cols-1 gap-4 pt-4 sm:grid-cols-2 lg:grid-cols-3'>
              {filterFields.map(({ key, label, numeric, date }) => (
                <div className='space-y-2' key={key}>
                  <label className='text-xs font-medium' htmlFor={`devrel-${key}`}>{t(label)}</label>
                  <Input id={`devrel-${key}`} className='h-11' value={draft[key]} onChange={(event) => updateDraft(key, event.target.value)} type={date && (!draft[key] || isDevRelDate(draft[key])) ? 'date' : 'text'} inputMode={numeric ? 'numeric' : undefined} placeholder={date ? 'YYYY-MM-DD' : undefined} autoComplete='off' />
                </div>
              ))}
              <div className='space-y-2'>
                <label className='text-xs font-medium' htmlFor='devrel-type'>{t('Account type')}</label>
                <select id='devrel-type' className={selectClass} value={draft.type} onChange={(event) => updateDraft('type', event.target.value)}>
                  <option value=''>{t('All account types')}</option>
                  <option value='User'>{t('User')}</option>
                  <option value='Organization'>{t('Organization')}</option>
                  <option value='Bot'>{t('Bot')}</option>
                </select>
              </div>
              <div className='space-y-2'>
                <label className='text-xs font-medium' htmlFor='devrel-profile'>{t('Profile metadata')}</label>
                <select id='devrel-profile' className={selectClass} value={draft.profile} onChange={(event) => updateDraft('profile', event.target.value)}>
                  <option value=''>{t('All sync states')}</option>
                  <option value='ready'>{t('Synced')}</option>
                  <option value='pending'>{t('Pending sync')}</option>
                </select>
              </div>
            </div>
          </details>
          {issue && (
            <div className='flex flex-wrap items-center gap-3 text-sm text-destructive' role='alert'>
              <p>{t(validationLabels[issue])}</p>
              {issue === 'invalidPage' && <Button type='button' variant='ghost' size='sm' onClick={() => go(filters)}>{t('First batch')}</Button>}
              {issue === 'invalidUser' && <Button type='button' variant='ghost' size='sm' onClick={() => { const { user: _user, ...rest } = search; go(rest) }}>{t('Close profile')}</Button>}
            </div>
          )}
        </form>

        {snapshotNotice && <p className='text-sm text-muted-foreground' role='status'>{t('The index was updated. Your filters are preserved; showing the first batch.')}</p>}

        <section aria-label={t('Search profiles')} aria-busy={query.isFetching && !urlIssue}>
          {page && (
            <div className='mb-2 space-y-2'>
              <div className='flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground'>
                <span>{t('{{total}} indexed', { total: formatDevRelMetric(page.counts.indexed, i18n.language) })}</span>
                <span>{t('{{total}} synced', { total: formatDevRelMetric(page.counts.ready, i18n.language) })}</span>
                <span>{t('{{total}} pending', { total: formatDevRelMetric(page.counts.pending, i18n.language) })}</span>
                <span>{t('{{total}} unavailable', { total: formatDevRelMetric(page.counts.unavailable, i18n.language) })}</span>
              </div>
              {page.sync.last_success_at && <p className='text-xs text-muted-foreground'>{t('Last successful sync: {{date}}', { date: formatDate(page.sync.last_success_at, i18n.language) })}</p>}
            </div>
          )}

          {!urlIssue && query.isPending && <Loading label={t('Loading profiles…')} />}
          {!urlIssue && query.isError && <RequestError title={t('Could not load the directory.')} error={query.error} onRetry={() => void query.refetch()} />}

          {page && (
            <>
              {page.users.length > 0 ? (
                <div className='grid grid-cols-1 gap-x-10 sm:grid-cols-2'>
                  {page.users.map((user) => <ProfileRow key={user.github.id} user={user} onOpen={() => go({ ...search, user: user.github.id })} />)}
                </div>
              ) : (
                <div className='py-12 text-center text-sm'>
                  {page.has_more || page.partial
                    ? <p className='text-muted-foreground'>{t('No matches in this batch. Continue searching the remaining index.')}</p>
                    : <><p className='font-medium'>{t('No matching profiles')}</p><p className='mt-2 text-muted-foreground'>{t('Try a different search or clear the filters.')}</p></>}
                </div>
              )}
              <div className='mt-6 flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between'>
                <div className='space-y-1 text-xs text-muted-foreground' aria-live='polite'>
                  <p>{t('{{count}} profiles in this batch', { count: page.users.length })}</p>
                  {page.partial && <p>{t('This batch reached its scan limit. More of the index can still be searched.')}</p>}
                </div>
                <div className='flex shrink-0 gap-2'>
                  {isLaterBatch && <Button type='button' variant='ghost' onClick={() => go(filters)}>{t('First batch')}</Button>}
                  {next && <Button type='button' variant='outline' onClick={() => go({ ...filters, ...next })}>{page.partial || page.users.length === 0 ? t('Continue searching') : t('Next batch')}</Button>}
                </div>
              </div>
            </>
          )}
        </section>

        <Dialog open={selectedId !== undefined} onOpenChange={(open) => { if (!open) { const { user: _user, ...rest } = search; go(rest) } }}>
          <DialogContent className='max-h-[85dvh] overflow-y-auto sm:max-w-2xl'>
            <div className='space-y-1.5 pr-6'>
              <DialogTitle>{detail.data?.user.github.name || detail.data?.user.github.login || t('GitHub profile')}</DialogTitle>
              <DialogDescription>{t('Find GitHub accounts using public profile data.')}</DialogDescription>
            </div>
            {detail.isPending && <Loading label={t('Loading profile…')} />}
            {detail.isError && <RequestError title={t('Could not load this profile.')} error={detail.error} onRetry={() => void detail.refetch()} />}
            {detail.data && <ProfileDetails key={detail.data.user.github.id} user={detail.data.user} />}
            <div className='flex justify-end pt-2'><Button type='button' variant='outline' onClick={() => { const { user: _user, ...rest } = search; go(rest) }}>{t('Close profile')}</Button></div>
          </DialogContent>
        </Dialog>
      </div>
    </main>
  )
}
