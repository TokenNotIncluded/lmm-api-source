/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { GitCommitHorizontal, Share2 } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Button, buttonVariants } from '@/components/ui/button'
import { copyToClipboard } from '@/lib/copy-to-clipboard'

import { forumCommitUrl, forumShareUrl } from './read'

export function EntryActions({
  post,
  title,
  sha,
  comment,
  commentPage,
  compact = false,
}: {
  post: string
  title: string
  sha?: string
  comment?: string
  commentPage?: number
  compact?: boolean
}) {
  const { t } = useTranslation()
  const shareLabel = t(comment ? 'Share comment' : 'Share post')
  const commitLabel = t('View original commit')
  const href = forumCommitUrl(sha)

  async function share() {
    const url = forumShareUrl(
      window.location.origin,
      post,
      comment,
      commentPage
    )
    if (navigator.share) {
      try {
        await navigator.share({ title, url })
        return
      } catch (error) {
        if (error instanceof Error && error.name === 'AbortError') return
      }
    }
    if (await copyToClipboard(url)) toast.success(t('Link copied'))
    else window.prompt(t('Copy this link'), url)
  }

  return (
    <div className='text-muted-foreground flex shrink-0 items-center gap-0.5'>
      <Button
        type='button'
        variant='ghost'
        size='icon'
        className={compact ? undefined : 'sm:w-auto sm:gap-2 sm:px-3'}
        aria-label={shareLabel}
        title={shareLabel}
        onClick={() => void share()}
      >
        <Share2 aria-hidden='true' />
        {!compact && <span className='hidden sm:inline'>{shareLabel}</span>}
      </Button>
      {href && (
        <a
          href={href}
          target='_blank'
          rel='noopener noreferrer'
          aria-label={commitLabel}
          title={`${commitLabel} · ${sha?.slice(0, 7)}`}
          className={buttonVariants({
            variant: 'ghost',
            size: 'icon',
            className: 'sm:w-auto sm:gap-2 sm:px-3',
          })}
        >
          <GitCommitHorizontal aria-hidden='true' className='size-5' />
          {compact ? (
            <code className='hidden text-xs sm:inline'>{sha?.slice(0, 7)}</code>
          ) : (
            <span className='hidden sm:inline'>{commitLabel}</span>
          )}
        </a>
      )}
    </div>
  )
}
