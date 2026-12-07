/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { createFileRoute } from '@tanstack/react-router'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { GitForumWriter } from '@/features/gitforum'
import {
  currentForumScope,
  forumFailure,
  loadForumContext,
  submitForum,
} from '@/features/gitforum/api'
import { registerGitForumTranslations } from '@/features/gitforum/i18n'
import {
  parseForumEmbedAction,
  sameForumScope,
  type ForumScope,
  type ForumSearch,
} from '@/features/gitforum/model'

export const Route = createFileRoute('/_authenticated/forum/')({
  component: ForumPage,
})

function ForumPage() {
  registerGitForumTranslations()
  const { t } = useTranslation()
  const frame = useRef<HTMLIFrameElement>(null)
  const [capability] = useState(() => crypto.randomUUID())
  const [draft, setDraft] = useState<ForumSearch>()

  useEffect(() => {
    const requests = new Map<string, AbortController>()
    const retry = new Map<string, { scope: ForumScope; liked: boolean }>()

    async function like(post: string, target: Window) {
      const scope = currentForumScope()
      if (!scope || requests.has(post)) return
      const request = new AbortController()
      requests.set(post, request)
      function reply(status: 'pending' | 'done' | 'error', liked?: boolean) {
        target.postMessage({ type: 'gitforum:like', capability, post, status, liked }, '*')
      }
      reply('pending')
      try {
        const previous = retry.get(post)
        let liked: boolean
        if (previous && sameForumScope(previous.scope, scope)) {
          liked = previous.liked
        } else {
          const context = await loadForumContext(scope, request.signal, post)
          if (typeof context.liked !== 'boolean') throw new Error('Missing like state')
          liked = !context.liked
        }
        retry.set(post, { scope, liked })
        await submitForum(scope, request.signal, {
          method: 'put',
          path: `/api/gitforum/posts/${post}/like`,
          body: { liked },
        })
        retry.delete(post)
        reply('done', liked)
      } catch (error) {
        const failure = forumFailure(error)
        if (!failure.uncertain) retry.delete(post)
        if (!request.signal.aborted) {
          toast.error(t(failure.message))
          reply('error')
        }
      } finally {
        requests.delete(post)
      }
    }

    function receive(event: MessageEvent<unknown>) {
      const target = frame.current?.contentWindow
      // The script-only sandbox assigns an opaque origin to every frame
      // document. Only our frame and its per-mount capability can select actions.
      if (!target || event.source !== target || event.origin !== 'null') return
      const intent = parseForumEmbedAction(event.data, capability)
      if (!intent) return
      if (intent.action === 'like' && intent.post) {
        void like(intent.post, target)
      } else {
        setDraft((current) => current ?? intent)
      }
    }

    window.addEventListener('message', receive)
    return () => {
      window.removeEventListener('message', receive)
      requests.forEach((request) => request.abort())
    }
  }, [capability, t])

  return (
    <>
      <iframe
        ref={frame}
        className='min-h-0 w-full flex-1 border-0'
        src={`https://lightjunction.github.io/gitforum/?embed=${capability}`}
        title={t('Forum')}
        referrerPolicy='no-referrer'
        sandbox='allow-scripts allow-popups allow-popups-to-escape-sandbox'
      />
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
    </>
  )
}
