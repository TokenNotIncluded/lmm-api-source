import { useLocation } from '@tanstack/react-router'
import { MessageSquarePlus } from 'lucide-react'
import { useEffect, useState } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import {
  Popover,
  PopoverContent,
  PopoverTitle,
  PopoverTrigger,
} from '@/components/ui/popover'
import { Textarea } from '@/components/ui/textarea'
import { getBuildVersion } from '@/lib/build-metadata'
import { openResolvedExternalUrl } from '@/lib/external-navigation'
import { cn } from '@/lib/utils'

const ISSUES_URL = 'https://github.com/TokenNotIncluded/lmm-api/issues/new'
const KINDS = ['Bug', 'Suggestion', 'Question'] as const
type Kind = (typeof KINDS)[number]

function buildFeedbackUrl(input: {
  kind: Kind
  message: string
  path: string
  version: string
  userAgent: string
}): string {
  const title = input.message.trim().split('\n')[0].slice(0, 80)
  const body = [
    input.message.trim(),
    '',
    '---',
    `Page: ${input.path}`,
    `Web version: ${input.version}`,
    `Browser: ${input.userAgent}`,
  ].join('\n')
  const params = new URLSearchParams({
    title: `[${input.kind}] ${title}`,
    body,
    labels: input.kind.toLowerCase(),
  })
  return `${ISSUES_URL}?${params.toString()}`
}

/** Quick-feedback entry; joins available page actions and sends nothing on its own. */
export function FeedbackWidget(props: { className?: string }) {
  const { t } = useTranslation()
  const pathname = useLocation({ select: (location) => location.pathname })
  const [open, setOpen] = useState(false)
  const [kind, setKind] = useState<Kind>('Suggestion')
  const [message, setMessage] = useState('')
  const [feedbackSlot, setFeedbackSlot] = useState<HTMLElement | null>(null)

  useEffect(() => {
    const observeSlot = () => {
      setFeedbackSlot(
        document.querySelector<HTMLElement>('[data-feedback-slot]') ??
          document.querySelector<HTMLElement>('[data-feedback-fallback]')
      )
    }
    const mutations = new MutationObserver(observeSlot)
    mutations.observe(document.body, { childList: true, subtree: true })
    observeSlot()
    return () => mutations.disconnect()
  }, [pathname])
  const kindLabels: Record<Kind, string> = {
    Bug: t('Report a problem'),
    Suggestion: t('Suggest an improvement'),
    Question: t('Ask a question'),
  }
  const canSend = message.trim().length >= 5

  const send = async () => {
    const url = buildFeedbackUrl({
      kind,
      message,
      path: pathname,
      version: getBuildVersion(),
      userAgent: navigator.userAgent,
    })
    if (await openResolvedExternalUrl(() => url)) {
      setMessage('')
      setOpen(false)
    }
  }

  const trigger = (
    <PopoverTrigger
      render={
        <Button
          type='button'
          variant={feedbackSlot ? 'ghost' : 'secondary'}
          size='icon'
          className={cn(
            'size-11 rounded-full',
            !feedbackSlot &&
              'fixed right-4 bottom-[calc(5rem+env(safe-area-inset-bottom))] z-40 shadow-md md:bottom-6',
            props.className
          )}
          aria-label={t('Feedback')}
          title={t('Feedback')}
          data-testid='feedback-trigger'
        />
      }
    >
      <MessageSquarePlus aria-hidden='true' />
    </PopoverTrigger>
  )

  return (
    <Popover open={open} onOpenChange={setOpen}>
      {feedbackSlot ? createPortal(trigger, feedbackSlot) : trigger}
      <PopoverContent
        align='end'
        side={feedbackSlot?.closest('header') ? 'bottom' : 'top'}
        className='w-80 max-w-[calc(100vw-1.5rem)] gap-3 rounded-2xl p-4'
      >
        <PopoverTitle className='text-sm'>{t('Quick feedback')}</PopoverTitle>
        <div className='flex flex-wrap gap-2' role='radiogroup'>
          {KINDS.map((item) => (
            <Button
              key={item}
              type='button'
              size='sm'
              role='radio'
              aria-checked={kind === item}
              variant={kind === item ? 'default' : 'outline'}
              className='min-h-11 rounded-full'
              onClick={() => setKind(item)}
            >
              {kindLabels[item]}
            </Button>
          ))}
        </div>
        <Textarea
          value={message}
          onChange={(event) => setMessage(event.target.value)}
          rows={4}
          maxLength={1000}
          aria-label={t('Describe what happened or what you would like')}
          placeholder={t('Describe what happened or what you would like')}
        />
        <p className='text-muted-foreground text-xs'>
          {t(
            'Opens a prefilled GitHub issue with this page address and browser version. Nothing is sent until you submit it there.'
          )}
        </p>
        <Button
          type='button'
          className='min-h-11'
          disabled={!canSend}
          onClick={() => void send()}
        >
          {t('Continue on GitHub')}
        </Button>
      </PopoverContent>
    </Popover>
  )
}
