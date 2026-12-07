/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { Link } from '@tanstack/react-router'
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { useAuthStore } from '@/stores/auth-store'

import {
  currentForumScope,
  forumFailure,
  loadForumContext,
  submitForum,
  type ForumContext,
  type ForumReceipt,
} from './api'
import { registerGitForumTranslations } from './i18n'
import {
  bodyBytes,
  createSubmission,
  failedForumAttempt,
  forumPostLink,
  httpsLink,
  MAX_BODY_BYTES,
  MAX_TITLE_CHARACTERS,
  sameForumScope,
  type ForumScope,
  type ForumSearch,
  type ForumAttempt,
} from './model'

type Failure = ReturnType<typeof forumFailure>

export function GitForumWriter({
  search,
  embedded = false,
}: {
  search: ForumSearch
  embedded?: boolean
}) {
  registerGitForumTranslations()
  const { t } = useTranslation()
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  const signedIn = useAuthStore((state) => !!state.auth.accessToken)
  if (search.invalid || !userId || !sessionId || !signedIn) {
    return (
      <section className='mx-auto w-full max-w-3xl px-4 py-12'>
        <p role='alert'>
          {t(
            search.invalid
              ? 'Invalid forum link.'
              : 'Sign in again to continue.',
          )}
        </p>
      </section>
    )
  }
  // A different account, login session or destination gets a fresh composer.
  return (
    <ForumComposer
      key={`${userId}:${sessionId}:${search.action}:${search.post ?? ''}`}
      scope={{ userId, sessionId }}
      search={search}
      embedded={embedded}
    />
  )
}

function ForumComposer({
  scope,
  search,
  embedded,
}: {
  scope: ForumScope
  search: ForumSearch
  embedded: boolean
}) {
  const { t } = useTranslation()
  const { userId, sessionId } = scope
  const [context, setContext] = useState<ForumContext | null>(null)
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState(false)
  const [revision, setRevision] = useState(0)
  const [title, setTitle] = useState('')
  const [body, setBody] = useState('')
  const [operationId, setOperationId] = useState(() => crypto.randomUUID())
  const [pending, setPending] = useState(false)
  const [receipt, setReceipt] = useState<ForumReceipt | null>(null)
  const [failure, setFailure] = useState<Failure | null>(null)
  const [validation, setValidation] = useState<string | null>(null)
  const [retryAt, setRetryAt] = useState(0)
  const [seconds, setSeconds] = useState(0)
  const mounted = useRef(false)
  const inFlight = useRef(false)
  const request = useRef<AbortController | null>(null)
  const attempt = useRef<ForumAttempt>(null)
  const bytes = bodyBytes(body)
  const titleLength = [...title].length
  const current = useCallback(
    () =>
      mounted.current &&
      sameForumScope({ userId, sessionId }, currentForumScope()),
    [userId, sessionId],
  )

  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
      request.current?.abort()
    }
  }, [])

  useEffect(() => {
    const controller = new AbortController()
    setLoading(true)
    setLoadError(false)
    void loadForumContext({ userId, sessionId }, controller.signal, search.post)
      .then((value) => {
        if (controller.signal.aborted || !current()) return
        if (search.action === 'like' && typeof value.liked !== 'boolean')
          throw new Error('Like status is unavailable')
        setContext(value)
      })
      .catch(() => {
        if (!controller.signal.aborted && current()) {
          setContext(null)
          setLoadError(true)
        }
      })
      .finally(() => {
        if (!controller.signal.aborted && current()) setLoading(false)
      })
    return () => controller.abort()
  }, [userId, sessionId, search.post, search.action, revision, current])

  useEffect(() => {
    if (!retryAt) {
      setSeconds(0)
      return
    }
    const update = () => {
      const remaining = Math.max(0, Math.ceil((retryAt - Date.now()) / 1000))
      setSeconds(remaining)
      if (!remaining) setRetryAt(0)
    }
    update()
    const timer = window.setInterval(update, 1000)
    return () => window.clearInterval(timer)
  }, [retryAt])

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!context || inFlight.current || Date.now() < retryAt || !current())
      return
    if (!attempt.current) {
      if (
        search.action === 'post' &&
        (!title.trim() || titleLength > MAX_TITLE_CHARACTERS)
      ) {
        setValidation('Enter a title of 1–200 characters.')
        return
      }
      if (
        search.action !== 'like' &&
        (!body.trim() || bytes > MAX_BODY_BYTES)
      ) {
        setValidation('Enter Markdown text up to 64 KiB.')
        return
      }
      attempt.current = {
        submission: createSubmission(
          search,
          operationId,
          title,
          body,
          !context.liked,
        ),
        uncertain: false,
      }
    }
    const submission = attempt.current.submission
    inFlight.current = true
    setPending(true)
    setValidation(null)
    setFailure(null)
    setReceipt(null)
    const controller = new AbortController()
    request.current = controller
    try {
      const result = await submitForum(scope, controller.signal, submission)
      if (!current()) return
      setReceipt(result)
      if (submission.method === 'put') {
        setContext((value) =>
          value ? { ...value, liked: submission.body.liked } : value,
        )
        attempt.current = null
      }
    } catch (error) {
      if (!current()) return
      const detail = forumFailure(error)
      attempt.current = failedForumAttempt(attempt.current, detail.uncertain)
      setFailure({ ...detail, uncertain: !!attempt.current?.uncertain })
      setSeconds(detail.retryAfter)
      setRetryAt(detail.retryAfter ? Date.now() + detail.retryAfter * 1000 : 0)
    } finally {
      inFlight.current = false
      if (current()) setPending(false)
    }
  }

  function writeAnother() {
    attempt.current = null
    setOperationId(crypto.randomUUID())
    setTitle('')
    setBody('')
    setReceipt(null)
    setFailure(null)
    setValidation(null)
    setRetryAt(0)
  }

  const heading =
    search.action === 'post'
      ? 'New post'
      : search.action === 'comment'
        ? 'Comment'
        : context?.liked
          ? 'Remove like'
          : 'Like this post'
  const action =
    search.action === 'post'
      ? 'Submit post'
      : search.action === 'comment'
        ? 'Submit comment'
        : context?.liked
          ? 'Unlike'
          : 'Like'
  const postLink = context
    ? forumPostLink(
        context.site_url,
        search.post ?? (receipt ? operationId : undefined),
      )
    : undefined

  return (
    <section
      className='mx-auto w-full max-w-3xl space-y-8 px-4 py-8 sm:px-8 sm:py-12'
      aria-labelledby='gitforum-title'
    >
      <header className='space-y-3'>
        {!embedded && (
          <Link
            to='/forum'
            className='text-muted-foreground text-sm underline-offset-4 hover:underline'
          >
            {t('Read forum')}
          </Link>
        )}
        <h1
          id='gitforum-title'
          className='text-3xl font-semibold tracking-tight'
        >
          {t(heading)}
        </h1>
        {context?.post && (
          <p className='text-xl leading-relaxed break-words'>
            {context.post.title}
          </p>
        )}
        {context && (
          <p className='text-muted-foreground text-sm'>
            {t('Posting as {{name}}', { name: context.author.name })}
          </p>
        )}
      </header>

      {loading && (
        <p role='status' className='text-muted-foreground'>
          {t('Loading forum…')}
        </p>
      )}
      {loadError && (
        <div className='space-y-4'>
          <p role='alert'>{t('Unable to load the forum.')}</p>
          <Button
            variant='outline'
            onClick={() => setRevision((value) => value + 1)}
          >
            {t('Retry')}
          </Button>
        </div>
      )}

      {receipt && (
        <div className='space-y-4 rounded-xl bg-muted/50 p-5' role='status'>
          <p>{t('Submitted. The forum updates after its next deployment.')}</p>
          <div className='flex flex-wrap gap-x-5 gap-y-3 text-sm'>
            <a
              className='underline underline-offset-4'
              href={httpsLink(receipt.content_url)}
              target='_blank'
              rel='noopener noreferrer'
            >
              {t('View submission')}
            </a>
            {receipt.commit_url && (
              <a
                className='underline underline-offset-4'
                href={httpsLink(receipt.commit_url)}
                target='_blank'
                rel='noopener noreferrer'
              >
                {t('View commit')}
              </a>
            )}
            {!embedded && postLink && (
              <a className='underline underline-offset-4' href={postLink}>
                {t('Read post')}
              </a>
            )}
          </div>
        </div>
      )}

      {context && !loading && (!receipt || search.action === 'like') && (
        <form
          className='space-y-6'
          onSubmit={submit}
          noValidate
          aria-busy={pending}
        >
          {search.action === 'post' && (
            <div className='space-y-2'>
              <label
                htmlFor='gitforum-post-title'
                className='text-sm font-medium'
              >
                {t('Title')}
              </label>
              <Input
                id='gitforum-post-title'
                value={title}
                onChange={(event) => setTitle(event.target.value)}
                disabled={pending}
                readOnly={!!failure?.uncertain}
                aria-describedby='gitforum-title-count'
                autoComplete='off'
              />
              <p
                id='gitforum-title-count'
                className={
                  titleLength > MAX_TITLE_CHARACTERS
                    ? 'text-destructive text-xs'
                    : 'text-muted-foreground text-xs'
                }
              >
                {t('{{count}} / 200 characters', { count: titleLength })}
              </p>
            </div>
          )}
          {search.action !== 'like' && (
            <div className='space-y-2'>
              <label htmlFor='gitforum-body' className='text-sm font-medium'>
                {t('Markdown text')}
              </label>
              <textarea
                id='gitforum-body'
                className='border-input bg-background focus-visible:ring-ring/30 min-h-64 w-full resize-y rounded-lg border px-4 py-3 text-base leading-relaxed outline-none focus-visible:ring-3 disabled:opacity-70'
                value={body}
                onChange={(event) => setBody(event.target.value)}
                disabled={pending}
                readOnly={!!failure?.uncertain}
                aria-describedby='gitforum-body-count gitforum-public'
              />
              <div className='text-muted-foreground flex flex-wrap justify-between gap-2 text-xs'>
                <p id='gitforum-public'>
                  {t('Posts and comments are public.')}
                </p>
                <p
                  id='gitforum-body-count'
                  className={
                    bytes > MAX_BODY_BYTES ? 'text-destructive' : undefined
                  }
                >
                  {t('{{count}} / 65,536 bytes', { count: bytes })}
                </p>
              </div>
            </div>
          )}
          {(validation || failure) && (
            <p role='alert' className='text-destructive text-sm'>
              {t(validation ?? failure!.message)}
            </p>
          )}
          {seconds > 0 && (
            <p role='status' className='text-muted-foreground text-sm'>
              {t('Try again in {{seconds}} seconds.', { seconds })}
            </p>
          )}
          <Button type='submit' disabled={pending || seconds > 0}>
            {t(pending ? 'Submitting…' : failure ? 'Retry submission' : action)}
          </Button>
        </form>
      )}
      {receipt && search.action !== 'like' && (
        <Button variant='outline' onClick={writeAnother}>
          {t(
            search.action === 'post'
              ? 'Write another post'
              : 'Write another comment',
          )}
        </Button>
      )}
    </section>
  )
}
