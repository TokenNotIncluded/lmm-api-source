/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useRouter } from '@tanstack/react-router'
import { isAxiosError } from 'axios'
import {
  CircleCheck, CircleDot, CircleMinus, Copy, Ellipsis, LoaderCircle, RotateCcw, Trash2,
} from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Button } from '@/components/ui/button'
import {
  Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle,
} from '@/components/ui/dialog'
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Input } from '@/components/ui/input'
import { useAuthStore } from '@/stores/auth-store'

import {
  currentForumScope, forumFailure, loadForumContext, submitForum, type ForumContext,
} from './api'
import {
  moderationRequest, originalPostId, sameForumScope, type ModerationAction, type PostStatus,
} from './model'

export function viewerKey(userId: number | undefined, sessionId: string | undefined, post: string) {
  return ['gitforum', 'viewer', userId, sessionId, post] as const
}

// Share one live read for the like, moderation controls and status. A missing
// post takes precedence over older Markdown still available on Pages.
export function usePostViewer(post: string) {
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  return useQuery({
    queryKey: viewerKey(userId, sessionId, post),
    queryFn: async ({ signal }) => {
      if (!userId || !sessionId) throw new Error('Missing forum session')
      try {
        const context = await loadForumContext({ userId, sessionId }, signal, post)
        if (typeof context.liked !== 'boolean') throw new Error('Missing like state')
        return context
      } catch (error) {
        if (isAxiosError(error) && error.response?.status === 404 &&
            error.response.data?.error?.code === 'POST_NOT_FOUND') return null
        throw error
      }
    },
    enabled: !!userId && !!sessionId,
    retry: false,
    staleTime: 60_000,
    gcTime: 30 * 60_000,
  })
}

const stateLabels = {
  open: ['Open discussion', CircleDot, 'text-success'],
  completed: ['Completed discussion', CircleCheck, 'text-primary'],
  duplicate: ['Duplicate discussion', Copy, 'text-muted-foreground'],
  closed: ['Closed discussion', CircleMinus, 'text-muted-foreground'],
} as const

export function PostState({ status }: { status: PostStatus }) {
  const { t } = useTranslation()
  const [label, Icon, color] = stateLabels[status]
  return (
    <span className={`inline-flex items-center gap-1 text-xs font-medium ${color}`}>
      <Icon aria-hidden='true' className='size-3.5' />
      {t(label)}
    </span>
  )
}

export function ManagePost({
  post, title, status, version, page, busy,
}: {
  post: string
  title: string
  status: PostStatus
  version: string
  page: number
  busy: boolean
}) {
  const { t } = useTranslation()
  const router = useRouter()
  const client = useQueryClient()
  const [dialog, setDialog] = useState<'duplicate' | 'delete'>()
  const [input, setInput] = useState('')
  const [inputError, setInputError] = useState<string>()
  const original = originalPostId(input, post, window.location.origin)
  const deleting = dialog === 'delete'
  const validation = inputError ?? (input.trim() && !original
    ? 'Enter a link or ID for another post in this forum.'
    : undefined)
  const invalid = !deleting && !!validation
  const scope = currentForumScope()
  const mutation = useMutation({
    retry: false,
    mutationFn: async (action: ModerationAction) => {
      if (!scope) throw new Error('Missing forum session')
      const request = moderationRequest(post, version, action, original)
      const receipt = await submitForum(scope, new AbortController().signal, request)
      return { request, receipt }
    },
    onSuccess: async ({ request, receipt }) => {
      if (!scope) return
      const key = viewerKey(scope.userId, scope.sessionId, post)
      await client.cancelQueries({ queryKey: key, exact: true })
      if (!sameForumScope(scope, currentForumScope())) return
      setDialog(undefined)
      if (request.method === 'delete') {
        client.setQueryData(key, null)
        const location = router.state.location
        if (/^\/forum\/?$/.test(location.pathname) &&
          new URLSearchParams(location.searchStr).get('post') === post) {
          void router.navigate({ to: '/forum', search: { page }, replace: true })
        }
      } else {
        const { status, duplicate_of } = request.body
        client.setQueryData<ForumContext | null>(key, (value) =>
          value?.post ? {
            ...value,
            locallyModerated: true,
            post: { ...value.post, status, duplicate_of, version: receipt.blob_sha },
          } : value,
        )
      }
      toast.success(t('Submitted. The forum updates after its next deployment.'))
    },
    onError: (error) => {
      if (!scope || !sameForumScope(scope, currentForumScope())) return
      const code = isAxiosError(error) ? error.response?.status : undefined
      const { uncertain, message } = forumFailure(error)
      if (uncertain || code === 409 || code === 403 || code === 404) {
        void client.invalidateQueries({ queryKey: viewerKey(scope.userId, scope.sessionId, post) })
      }
      if (dialog === 'duplicate' && original && (code === 400 || code === 404)) {
        setInputError(code === 400
          ? 'Choose a post that is not marked as a duplicate.'
          : 'Original post not found.')
        return
      }
      toast.error(t(
        code === 409 ? 'This post changed. Check its status and try again.' :
        code === 403 ? 'You do not have permission to manage this post.' :
        code === 429 || code === 401 ? message :
        'Could not confirm the change. Refresh this post before trying again.',
      ))
    },
  })
  const disabled = busy || mutation.isPending || !scope
  function submit(action: ModerationAction) {
    if (!disabled) mutation.mutate(action)
  }

  const action = deleting ? 'Delete post' : 'Close as duplicate'
  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger
          disabled={disabled}
          aria-label={t('Manage post')}
          title={t('Manage post')}
          render={<Button variant='ghost' size='icon' className='-mt-1 shrink-0' />}
        >
          {mutation.isPending ? <LoaderCircle className='animate-spin' /> : <Ellipsis />}
        </DropdownMenuTrigger>
        <DropdownMenuContent align='end' className='w-max max-w-[calc(100vw-2rem)]'>
          {status === 'open' ? (
            <>
              <DropdownMenuItem onClick={() => submit('completed')}>
                <CircleCheck /> {t('Close as completed')}
              </DropdownMenuItem>
              <DropdownMenuItem onClick={() => {
                setInput('')
                setInputError(undefined)
                setDialog('duplicate')
              }}>
                <Copy /> {t('Close as duplicate')}
              </DropdownMenuItem>
              <DropdownMenuItem onClick={() => submit('closed')}>
                <CircleMinus /> {t('Close post')}
              </DropdownMenuItem>
            </>
          ) : (
            <DropdownMenuItem onClick={() => submit('open')}>
              <RotateCcw /> {t('Reopen post')}
            </DropdownMenuItem>
          )}
          <DropdownMenuSeparator />
          <DropdownMenuItem variant='destructive' onClick={() => setDialog('delete')}>
            <Trash2 /> {t('Delete post')}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <Dialog
        open={!!dialog}
        onOpenChange={(open) => {
          if (!open && !mutation.isPending) setDialog(undefined)
        }}
      >
        <DialogContent showCloseButton={false}>
          <DialogHeader>
            <DialogTitle>{t(action)}</DialogTitle>
            <DialogDescription className='line-clamp-3'>{title}</DialogDescription>
          </DialogHeader>
          {deleting ? (
            <p>{t('This removes the post and its comments from the forum. They remain in public Git history.')}</p>
          ) : (
            <div className='min-w-0 space-y-2'>
              <label htmlFor='forum-original'>{t('Original post link or ID (optional)')}</label>
              <Input
                id='forum-original'
                autoComplete='off'
                value={input}
                disabled={mutation.isPending}
                onChange={(event) => {
                  setInputError(undefined)
                  setInput(event.target.value)
                }}
                aria-invalid={invalid}
                aria-describedby={invalid ? 'forum-original-error' : undefined}
              />
              {validation && (
                <p role='alert' id='forum-original-error' className='text-destructive text-sm'>
                  {t(validation)}
                </p>
              )}
            </div>
          )}
          <DialogFooter>
            <Button
              variant='outline'
              disabled={mutation.isPending}
              onClick={() => setDialog(undefined)}
            >
              {t('Cancel')}
            </Button>
            <Button
              variant={deleting ? 'destructive' : 'default'}
              disabled={disabled || invalid}
              className='h-auto min-h-10 whitespace-normal'
              onClick={() => dialog && submit(dialog)}
            >
              {t(mutation.isPending ? 'Submitting…' : action)}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  )
}
