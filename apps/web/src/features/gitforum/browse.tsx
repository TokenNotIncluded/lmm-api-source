/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { Heart, MessageSquare } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { Markdown } from '@/components/ui/markdown'
import { useAuthStore } from '@/stores/auth-store'

import {
  currentForumScope,
  forumFailure,
  loadForumContext,
  submitForum,
  type ForumContext,
} from './api'
import { EntryActions } from './entry-actions'
import { registerGitForumTranslations } from './i18n'
import { GitForumWriter } from './index'
import {
  repairForumCodeFence,
  sameForumScope,
  type ForumScope,
  type ForumSearch,
} from './model'
import { ManagePost, PostState } from './moderation'
import {
  readForumComments,
  readForumList,
  readForumPost,
  type ForumBrowseSearch,
  type ForumDetail,
  type ForumSummary,
} from './read'
import { usePostViewer, viewerKey } from './use-post-viewer'

export function ForumBrowser({ search }: { search: ForumBrowseSearch }) {
  registerGitForumTranslations()
  const { t } = useTranslation()
  const [draft, setDraft] = useState<ForumSearch>()
  const scroll = useRef<HTMLElement>(null)
  const page = search.page ?? 1
  useEffect(() => {
    scroll.current?.scrollTo({ top: 0 })
  }, [page, search.post, search.commentPage])

  return (
    <main ref={scroll} className='min-h-0 flex-1 overflow-y-auto'>
      <div className='mx-auto w-full max-w-4xl space-y-6 px-4 py-6 sm:px-8'>
        <header className='flex items-center justify-between gap-3'>
          {search.post ? (
            <Link
              to='/forum'
              search={{ page }}
              className='text-sm underline-offset-4 hover:underline'
            >
              {t('Read forum')}
            </Link>
          ) : (
            <h1 className='text-2xl font-semibold'>{t('Forum')}</h1>
          )}
          <Button size='sm' onClick={() => setDraft({ action: 'post' })}>
            {t('New post')}
          </Button>
        </header>
        {search.post ? (
          <ForumThread
            key={search.post}
            post={search.post}
            page={page}
            commentPage={search.commentPage ?? 1}
            selectedComment={search.comment}
            onComment={() => setDraft({ action: 'comment', post: search.post })}
          />
        ) : (
          <ForumList page={page} />
        )}
      </div>
      <Dialog
        open={Boolean(draft)}
        onOpenChange={(open) => !open && setDraft(undefined)}
      >
        {draft && (
          <DialogContent className='gap-0 p-0 sm:max-w-3xl sm:p-0'>
            <DialogTitle className='sr-only'>
              {t(draft.action === 'post' ? 'New post' : 'Comment')}
            </DialogTitle>
            <GitForumWriter search={draft} embedded />
          </DialogContent>
        )}
      </Dialog>
    </main>
  )
}

function ForumList({ page }: { page: number }) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  const query = useQuery({
    queryKey: ['gitforum', 'list', page],
    queryFn: ({ signal }) => readForumList(page, signal),
    // A shared link may be the first page visited. Prefer the session's live
    // post context while Pages is still publishing the new list.
    select: (list) => ({
      ...list,
      posts: list.posts.flatMap((item) => {
        const cached = client.getQueryState<ForumContext | null>(
          viewerKey(userId, sessionId, item.id)
        )
        if (cached?.data === null) return []
        // Older reads must not mask a newer publish. Only a locally confirmed
        // moderation can outlive the normal one-minute read window.
        if (
          !cached?.data ||
          (!cached.data.locallyModerated &&
            Date.now() - cached.dataUpdatedAt >= 60_000)
        ) {
          return [item]
        }
        const live = cached.data.post
        return [live?.status ? { ...item, status: live.status } : item]
      }),
    }),
    staleTime: 60_000,
  })
  if (!query.data) {
    return (
      <ForumStatus failed={query.isError} retry={() => void query.refetch()} />
    )
  }
  return (
    <>
      {query.data.posts.length ? (
        <ul className='divide-y rounded-xl border'>
          {query.data.posts.map((post) => (
            <li key={post.id} className='flex items-center gap-1 pr-2 sm:pr-4'>
              <Link
                to='/forum'
                search={{ post: post.id, page }}
                className='hover:bg-muted/50 min-w-0 flex-1 space-y-2 rounded-lg py-4 pl-4 sm:pl-6'
              >
                <h2 className='font-medium break-words'>{post.title}</h2>
                <PostMeta post={post} counts />
              </Link>
              <EntryActions
                post={post.id}
                title={post.title}
                sha={post.commit_sha}
                compact
              />
            </li>
          ))}
        </ul>
      ) : (
        <p className='text-muted-foreground py-8'>{t('No discussions yet')}</p>
      )}
      <ForumPagination search={{ page }} page={page} pages={query.data.pages} />
    </>
  )
}

function ForumThread({
  post,
  page,
  commentPage,
  selectedComment,
  onComment,
}: {
  post: string
  page: number
  commentPage: number
  selectedComment?: string
  onComment: () => void
}) {
  const { t } = useTranslation()
  const thread = useQuery({
    queryKey: ['gitforum', 'post', post],
    queryFn: ({ signal }) => readForumPost(post, signal),
    staleTime: 60_000,
  })
  const moreComments = useQuery({
    queryKey: ['gitforum', 'comments', post, commentPage],
    queryFn: ({ signal }) => readForumComments(post, commentPage, signal),
    enabled: commentPage > 1,
    staleTime: 60_000,
  })
  const viewer = usePostViewer(post)
  const detail = thread.data
  const comments =
    commentPage === 1 ? detail?.comments : moreComments.data?.comments
  const target = useRef<HTMLElement>(null)
  const found =
    !!detail && comments?.some((item) => item.id === selectedComment)
  useEffect(() => {
    if (!found) return
    // Run after the thread's initial scroll reset and the requested page load.
    const frame = requestAnimationFrame(() => {
      target.current?.focus({ preventScroll: true })
      target.current?.scrollIntoView({ block: 'center' })
    })
    return () => cancelAnimationFrame(frame)
  }, [selectedComment, commentPage, found])
  if (viewer.data === null) {
    return <p role='status'>{t('This post is no longer available.')}</p>
  }
  if (!detail) {
    return (
      <ForumStatus
        failed={thread.isError}
        retry={() => void thread.refetch()}
      />
    )
  }
  const live = viewer.data?.post
  const status = live?.status ?? detail.status
  const original = live?.status ? live.duplicate_of : detail.duplicate_of
  return (
    <>
      <article className='space-y-4 rounded-xl border p-4 break-words sm:p-6'>
        <div className='flex items-start justify-between gap-2'>
          <h1 className='min-w-0 text-2xl font-semibold'>{detail.title}</h1>
          {viewer.data?.can_moderate && live?.version && !viewer.isError && (
            <ManagePost
              key={JSON.stringify([currentForumScope(), live.version])}
              post={post}
              title={detail.title}
              status={status}
              version={live.version}
              page={page}
              busy={viewer.isFetching}
            />
          )}
        </div>
        <div className='flex flex-wrap items-center gap-x-3 gap-y-2'>
          <PostState status={status} />
          {status === 'duplicate' && original && original !== post && (
            <Link
              to='/forum'
              search={{ post: original }}
              className='text-primary text-sm underline-offset-4 hover:underline'
            >
              {t('View original post')}
            </Link>
          )}
          <PostMeta post={detail} />
        </div>
        <Markdown publicContent>{repairForumCodeFence(detail.body)}</Markdown>
        <div className='flex flex-wrap items-center gap-2 border-t pt-4'>
          <LikeButton post={detail} viewer={viewer} />
          <Button variant='outline' onClick={onComment}>
            <MessageSquare aria-hidden='true' />
            {t('Comment')}
          </Button>
          <div className='ml-auto'>
            <EntryActions
              post={post}
              title={detail.title}
              sha={detail.commit_sha}
            />
          </div>
        </div>
      </article>
      <section aria-label={t('Comment')} className='space-y-4'>
        <h2 className='text-lg font-semibold'>
          {t('Comment')} · {detail.comment_count}
        </h2>
        {!comments && (
          <ForumStatus
            failed={moreComments.isError}
            retry={() => void moreComments.refetch()}
          />
        )}
        {comments?.map((comment) => (
          <article
            key={comment.id}
            id={`comment-${comment.id}`}
            ref={comment.id === selectedComment ? target : undefined}
            tabIndex={-1}
            aria-current={comment.id === selectedComment ? 'true' : undefined}
            className='aria-current:border-primary/40 aria-current:bg-primary/5 space-y-2 rounded-xl border px-4 pt-2 pb-4 break-words outline-none'
          >
            <div className='flex items-center justify-between gap-2'>
              <PostMeta post={comment} />
              <EntryActions
                post={post}
                title={detail.title}
                comment={comment.id}
                commentPage={commentPage}
                sha={comment.commit_sha}
                compact
              />
            </div>
            <Markdown publicContent>
              {repairForumCodeFence(comment.body)}
            </Markdown>
          </article>
        ))}
        <ForumPagination
          search={{ post, page }}
          page={commentPage}
          pages={moreComments.data?.pages ?? detail.comment_pages}
          comments
        />
      </section>
    </>
  )
}

type LikeIntent = { scope: ForumScope; liked: boolean }

function LikeButton({
  post,
  viewer: status,
}: {
  post: ForumDetail
  viewer: ReturnType<typeof usePostViewer>
}) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  const mutation = useMutation({
    mutationFn: async ({ scope, liked }: LikeIntent) => {
      const signal = new AbortController().signal
      try {
        await submitForum(scope, signal, {
          method: 'put',
          path: `/api/gitforum/posts/${post.id}/like`,
          body: { liked },
        })
      } catch (error) {
        if (
          !forumFailure(error).uncertain ||
          !sameForumScope(scope, currentForumScope())
        ) {
          throw error
        }
        // A lost receipt can follow a successful write. Read once before offering a retry.
        const actual = await loadForumContext(scope, signal, post.id).catch(
          () => undefined
        )
        if (actual?.liked !== liked) throw error
      }
    },
    onSuccess: async (_, { scope, liked }) => {
      const key = viewerKey(scope.userId, scope.sessionId, post.id)
      await client.cancelQueries({ queryKey: key, exact: true })
      if (!sameForumScope(scope, currentForumScope())) return
      const previous = client.getQueryData<ForumContext | null>(key)
      if (!previous || previous.liked === liked) return
      client.setQueryData(key, { ...previous, liked })
      const adjust = (count: number) => Math.max(0, count + (liked ? 1 : -1))
      client.setQueryData<ForumDetail>(
        ['gitforum', 'post', post.id],
        (detail) => detail && { ...detail, likes: adjust(detail.likes) }
      )
      client.setQueriesData<Awaited<ReturnType<typeof readForumList>>>(
        { queryKey: ['gitforum', 'list'] },
        (list) =>
          list && {
            ...list,
            posts: list.posts.map((item) =>
              item.id === post.id
                ? { ...item, likes: adjust(item.likes) }
                : item
            ),
          }
      )
    },
    onError: (error, { scope }) => {
      if (sameForumScope(scope, currentForumScope())) {
        toast.error(t(forumFailure(error).message))
      }
    },
  })
  if (status.isError) {
    return (
      <Button
        variant='outline'
        disabled={status.isFetching}
        onClick={() => void status.refetch()}
      >
        <Heart aria-hidden='true' />
        {t('Retry')}
      </Button>
    )
  }
  const liked = status.data?.liked
  const retry =
    mutation.isError &&
    forumFailure(mutation.error).uncertain &&
    mutation.variables.scope.userId === userId &&
    mutation.variables.scope.sessionId === sessionId
      ? mutation.variables
      : undefined
  return (
    <Button
      variant='outline'
      aria-pressed={Boolean(liked)}
      disabled={
        !sessionId ||
        mutation.isPending ||
        status.isPending ||
        status.isFetching
      }
      onClick={() => {
        if (!userId || !sessionId || liked === undefined) return
        mutation.mutate(
          retry ?? { scope: { userId, sessionId }, liked: !liked }
        )
      }}
    >
      <Heart
        aria-hidden='true'
        className={liked ? 'fill-current' : undefined}
      />
      {t(retry ? 'Retry submission' : liked ? 'Unlike' : 'Like')} · {post.likes}
    </Button>
  )
}

function PostMeta({
  post,
  counts,
}: {
  post: Pick<ForumSummary, 'author' | 'created_at'> & Partial<ForumSummary>
  counts?: boolean
}) {
  const { t, i18n } = useTranslation()
  return (
    <div className='text-muted-foreground flex min-w-0 flex-wrap gap-x-3 gap-y-1 text-xs [overflow-wrap:anywhere]'>
      {counts && post.status && <PostState status={post.status} />}
      <span>{post.author}</span>
      <time dateTime={post.created_at}>
        {new Date(post.created_at).toLocaleDateString(i18n.language)}
      </time>
      {counts && (
        <>
          <span
            className='inline-flex items-center gap-1'
            aria-label={`${t('Comment')} ${post.comment_count}`}
          >
            <MessageSquare className='size-3' aria-hidden='true' />{' '}
            {post.comment_count}
          </span>
          <span
            className='inline-flex items-center gap-1'
            aria-label={`${t('Like')} ${post.likes}`}
          >
            <Heart className='size-3' aria-hidden='true' /> {post.likes}
          </span>
        </>
      )}
    </div>
  )
}

function ForumStatus({
  failed,
  retry,
}: {
  failed: boolean
  retry: () => void
}) {
  const { t } = useTranslation()
  return failed ? (
    <div role='alert' className='space-y-3'>
      <p>{t('Unable to load the forum.')}</p>
      <Button variant='outline' onClick={retry}>
        {t('Retry')}
      </Button>
    </div>
  ) : (
    <p role='status' className='text-muted-foreground'>
      {t('Loading forum…')}
    </p>
  )
}

function ForumPagination({
  search,
  page,
  pages,
  comments,
}: {
  search: ForumBrowseSearch
  page: number
  pages: number
  comments?: boolean
}) {
  const { t } = useTranslation()
  if (pages < 2) return null
  const key = comments ? 'commentPage' : 'page'
  return (
    <nav className='flex items-center justify-between gap-3 text-sm'>
      {page > 1 ? (
        <Link to='/forum' search={{ ...search, [key]: page - 1 }}>
          {t('Previous')}
        </Link>
      ) : (
        <span />
      )}
      <span>
        {page} / {pages}
      </span>
      {page < pages ? (
        <Link to='/forum' search={{ ...search, [key]: page + 1 }}>
          {t('Next')}
        </Link>
      ) : (
        <span />
      )}
    </nav>
  )
}
