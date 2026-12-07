/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useMutation, useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { Heart, MessageSquare } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { Markdown } from '@/components/ui/markdown'
import { useAuthStore } from '@/stores/auth-store'

import { currentForumScope, forumFailure, loadForumContext, submitForum } from './api'
import { registerGitForumTranslations } from './i18n'
import { GitForumWriter } from './index'
import { sameForumScope, type ForumScope, type ForumSearch } from './model'
import {
  readForumComments,
  readForumList,
  readForumPost,
  type ForumBrowseSearch,
  type ForumDetail,
  type ForumSummary,
} from './read'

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
            <Link to='/forum' search={{ page }} className='text-sm underline-offset-4 hover:underline'>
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
            onComment={() => setDraft({ action: 'comment', post: search.post })}
          />
        ) : (
          <ForumList page={page} />
        )}
      </div>
      <Dialog open={Boolean(draft)} onOpenChange={(open) => !open && setDraft(undefined)}>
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
  const query = useQuery({
    queryKey: ['gitforum', 'list', page],
    queryFn: ({ signal }) => readForumList(page, signal),
    staleTime: 60_000,
  })
  if (!query.data) return <ForumStatus failed={query.isError} retry={() => void query.refetch()} />
  return (
    <>
      {query.data.posts.length ? (
        <ul className='divide-y rounded-xl border'>
          {query.data.posts.map((post) => (
            <li key={post.id}>
              <Link
                to='/forum'
                search={{ post: post.id, page }}
                className='block space-y-2 p-4 hover:bg-muted/50 sm:px-6'
              >
                <h2 className='break-words font-medium'>{post.title}</h2>
                <PostMeta post={post} counts />
              </Link>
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
  onComment,
}: {
  post: string
  page: number
  commentPage: number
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
  const detail = thread.data
  if (!detail) return <ForumStatus failed={thread.isError} retry={() => void thread.refetch()} />
  const comments = commentPage === 1 ? detail.comments : moreComments.data?.comments
  return (
    <>
      <article className='space-y-4 break-words rounded-xl border p-4 sm:p-6'>
        <h1 className='text-2xl font-semibold'>{detail.title}</h1>
        <PostMeta post={detail} />
        <Markdown publicContent>{detail.body}</Markdown>
        <div className='flex flex-wrap gap-2 border-t pt-4'>
          <LikeButton post={detail} />
          <Button variant='outline' onClick={onComment}>
            <MessageSquare aria-hidden='true' />
            {t('Comment')}
          </Button>
        </div>
      </article>
      <section aria-label={t('Comment')} className='space-y-4'>
        <h2 className='text-lg font-semibold'>{t('Comment')} · {detail.comment_count}</h2>
        {!comments && <ForumStatus failed={moreComments.isError} retry={() => void moreComments.refetch()} />}
        {comments?.map((comment) => (
          <article key={comment.id} className='space-y-2 break-words rounded-xl border p-4'>
            <PostMeta post={comment} />
            <Markdown publicContent>{comment.body}</Markdown>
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

function LikeButton({ post }: { post: ForumDetail }) {
  const { t } = useTranslation()
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  const [result, setResult] = useState<{ scope: ForumScope; liked: boolean; initial: boolean }>()
  const retry = useRef<{ scope: ForumScope; liked: boolean; initial: boolean }>(undefined)
  const status = useQuery({
    queryKey: ['gitforum', 'viewer-like', userId, sessionId, post.id],
    queryFn: async ({ signal }) => {
      const scope = currentForumScope()
      if (!scope || scope.userId !== userId || scope.sessionId !== sessionId) {
        throw new Error('Missing forum session')
      }
      const context = await loadForumContext(scope, signal, post.id)
      if (typeof context.liked !== 'boolean') throw new Error('Missing like state')
      return context.liked
    },
    enabled: !!userId && !!sessionId,
    retry: false,
    staleTime: 60_000,
  })
  const current = result && result.scope.userId === userId && result.scope.sessionId === sessionId
    ? result
    : undefined
  const mutation = useMutation({
    mutationFn: async () => {
      const scope = currentForumScope()
      if (!scope) throw new Error('Missing forum session')
      const signal = new AbortController().signal
      let intent = retry.current
      if (!intent || !sameForumScope(intent.scope, scope)) {
        const actual = current?.liked ?? status.data ?? (await status.refetch()).data
        if (typeof actual !== 'boolean') throw new Error('Missing like state')
        intent = { scope, liked: !actual, initial: current?.initial ?? actual }
        retry.current = intent
      }
      await submitForum(scope, signal, {
        method: 'put',
        path: `/api/gitforum/posts/${post.id}/like`,
        body: { liked: intent.liked },
      })
      retry.current = undefined
      return intent
    },
    onSuccess: setResult,
    onError: (error) => toast.error(t(forumFailure(error).message)),
  })
  const liked = current?.liked ?? status.data
  const count = current
    ? Math.max(0, post.likes + Number(current.liked) - Number(current.initial))
    : post.likes
  return (
    <Button
      variant='outline'
      aria-pressed={Boolean(liked)}
      disabled={!sessionId || mutation.isPending || status.isPending}
      onClick={() => mutation.mutate()}
    >
      <Heart aria-hidden='true' className={liked ? 'fill-current' : undefined} />
      {t(liked ? 'Unlike' : 'Like')} · {count}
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
    <div className='text-muted-foreground flex flex-wrap gap-x-3 gap-y-1 text-xs'>
      <span>{post.author}</span>
      <time dateTime={post.created_at}>{new Date(post.created_at).toLocaleDateString(i18n.language)}</time>
      {counts && (
        <>
          <span className='inline-flex items-center gap-1' aria-label={`${t('Comment')} ${post.comment_count}`}>
            <MessageSquare className='size-3' aria-hidden='true' /> {post.comment_count}
          </span>
          <span className='inline-flex items-center gap-1' aria-label={`${t('Like')} ${post.likes}`}>
            <Heart className='size-3' aria-hidden='true' /> {post.likes}
          </span>
        </>
      )}
    </div>
  )
}

function ForumStatus({ failed, retry }: { failed: boolean; retry: () => void }) {
  const { t } = useTranslation()
  return failed ? (
    <div role='alert' className='space-y-3'>
      <p>{t('Unable to load the forum.')}</p>
      <Button variant='outline' onClick={retry}>{t('Retry')}</Button>
    </div>
  ) : (
    <p role='status' className='text-muted-foreground'>{t('Loading forum…')}</p>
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
      {page > 1 ? <Link to='/forum' search={{ ...search, [key]: page - 1 }}>{t('Previous')}</Link> : <span />}
      <span>{page} / {pages}</span>
      {page < pages ? <Link to='/forum' search={{ ...search, [key]: page + 1 }}>{t('Next')}</Link> : <span />}
    </nav>
  )
}
