/*
Copyright (C) 2023-2026 QuantumNous

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program. If not, see <https://www.gnu.org/licenses/>.

For commercial licensing, please contact support@quantumnous.com
*/
import { zodResolver } from '@hookform/resolvers/zod'
import {
  Copy01Icon,
  HelpCircleIcon,
  InformationCircleIcon,
  Invoice02Icon,
  MailSend01Icon,
  MoneyReceiveCircleIcon,
  ReceiptDollarIcon,
  UserShield01Icon,
  Wrench01Icon,
} from '@hugeicons/core-free-icons'
import { HugeiconsIcon } from '@hugeicons/react'
import { useQueryClient } from '@tanstack/react-query'
import { type FormEvent, useState } from 'react'
import { Controller, useForm, useWatch } from 'react-hook-form'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Main } from '@/components/layout'
import {
  CardStaggerContainer,
  CardStaggerItem,
} from '@/components/page-transition'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import {
  Field,
  FieldDescription,
  FieldError,
  FieldGroup,
  FieldLabel,
  FieldLegend,
  FieldSet,
} from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Textarea } from '@/components/ui/textarea'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { openBountyDispute } from '@/features/open-source-bounties/api'
import { isConsoleActivated } from '@/lib/console-activation'
import { copyToClipboard } from '@/lib/copy-to-clipboard'
import { useAuthStore } from '@/stores/auth-store'

import { buildSupportTicketText } from './lib'
import { SupportConversation } from './support-conversation'
import type {
  BountyDisputeReason,
  SupportTicketCategory,
  SupportTicketDraft,
  SupportTicketLabels,
} from './types'
import { supportTicketSchema, type SupportTicketForm } from './validation'

const CATEGORY_META = [
  {
    value: 'refund',
    labelKey: 'Refund request',
    descriptionKey: 'Request a refund for an eligible payment.',
    icon: MoneyReceiveCircleIcon,
  },
  {
    value: 'invoice',
    labelKey: 'Invoice request',
    descriptionKey: 'Ask for an invoice or billing document.',
    icon: Invoice02Icon,
  },
  {
    value: 'technical',
    labelKey: 'Technical support',
    descriptionKey: 'Get help with API errors or integration issues.',
    icon: Wrench01Icon,
  },
  {
    value: 'billing',
    labelKey: 'Billing issue',
    descriptionKey: 'Report an incorrect charge or balance.',
    icon: ReceiptDollarIcon,
  },
  {
    value: 'account',
    labelKey: 'Account & access',
    descriptionKey: 'Get help signing in or managing account access.',
    icon: UserShield01Icon,
  },
  {
    value: 'other',
    labelKey: 'Other request',
    descriptionKey: 'Contact support about something else.',
    icon: HelpCircleIcon,
  },
] as const satisfies ReadonlyArray<{
  value: SupportTicketCategory
  labelKey: string
  descriptionKey: string
  icon: typeof HelpCircleIcon
}>

const DISPUTE_REASON_META = [
  ['merged_but_unpaid', 'Fix merged but bounty unpaid'],
  ['requirements_met_but_rejected', 'Requirements met but submission rejected'],
  ['misleading_requirements', 'Misleading or changed requirements'],
  ['abusive_conduct', 'Abusive conduct'],
  ['other', 'Other bounty dispute'],
] as const satisfies ReadonlyArray<readonly [BountyDisputeReason, string]>

const NEUTRAL_CATEGORY_VALUES = new Set<SupportTicketCategory>([
  'refund',
  'invoice',
  'billing',
  'account',
  'other',
])

export function SupportTicket({
  initialSearch,
}: {
  initialSearch?: {
    category?: SupportTicketCategory
    referenceId?: string
  }
}) {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const user = useAuthStore((state) => state.auth.user)
  const authenticated = isConsoleActivated(user)
  const categoryMeta = authenticated
    ? CATEGORY_META
    : CATEGORY_META.filter((category) =>
        NEUTRAL_CATEGORY_VALUES.has(category.value)
      )
  const requestedCategory = initialSearch?.category
  const dispute =
    authenticated &&
    requestedCategory === 'bounty_dispute' &&
    /^[1-9]\d*$/.test(initialSearch?.referenceId ?? '') &&
    Number.isSafeInteger(Number(initialSearch?.referenceId))
  const initialCategory = dispute
    ? 'bounty_dispute'
    : (categoryMeta.find((category) => category.value === requestedCategory)
        ?.value ?? (authenticated ? 'technical' : 'account'))
  const [submitting, setSubmitting] = useState(false)
  const {
    control,
    register,
    handleSubmit,
    getValues,
    trigger,
    formState: { errors },
  } = useForm<SupportTicketForm>({
    resolver: zodResolver(supportTicketSchema),
    defaultValues: {
      category: initialCategory,
      disputeReason: 'merged_but_unpaid',
      contactEmail: user?.email ?? '',
      referenceId: initialSearch?.referenceId ?? '',
      subject: '',
      details: '',
    },
  })
  const selectedCategory = useWatch({ control, name: 'category' })

  const labels: SupportTicketLabels = {
    ticketType: t('Ticket type'),
    accountId: t('Account ID'),
    username: t('Username'),
    contactEmail: t('Contact email'),
    referenceId: t('Reference ID'),
    subject: t('Subject'),
    details: t('Details'),
  }

  const prepareTicket = (values: SupportTicketForm) => {
    const category = categoryMeta.find((item) => item.value === values.category)
    const draft: SupportTicketDraft = {
      ...values,
      categoryLabel:
        values.category === 'bounty_dispute'
          ? t('Bounty dispute')
          : t(category?.labelKey ?? 'Other request'),
    }
    const text = buildSupportTicketText(
      draft,
      { id: user?.id, username: user?.username },
      labels
    )
    return { text }
  }

  const submitDispute = handleSubmit(async (values) => {
    if (authenticated && values.category === 'bounty_dispute') {
      const challengeId = Number(values.referenceId)
      if (
        !window.confirm(
          t(
            'Submit this bounty dispute for third-party administrator review? The linked evidence and mutual ratings will be visible to the reviewer.'
          )
        )
      ) {
        return
      }
      setSubmitting(true)
      try {
        await openBountyDispute(challengeId, {
          reason: values.disputeReason,
          statement: `${values.subject.trim()}\n\n${values.details.trim()}`,
        })
        await queryClient.invalidateQueries({
          queryKey: ['open-source-bounties', 'disputes'],
        })
        toast.success(
          t('Bounty dispute submitted for third-party administrator review.')
        )
      } catch (error) {
        toast.error(
          error instanceof Error
            ? error.message
            : t('Unable to submit the bounty dispute.')
        )
      } finally {
        setSubmitting(false)
      }
      return
    }
  })

  const handleFormSubmit = (event: FormEvent<HTMLFormElement>) => {
    if (authenticated && selectedCategory === 'bounty_dispute') {
      void submitDispute(event)
      return
    }

    event.preventDefault()
  }

  const copyTicket = async () => {
    if (!(await trigger())) return

    try {
      const { text } = prepareTicket(getValues())
      const copied = await copyToClipboard(text)
      if (copied) {
        toast.success(t('Ticket copied to clipboard'))
      } else {
        toast.error(t('Unable to copy the ticket'))
      }
    } catch {
      toast.error(t('Unable to copy the ticket'))
    }
  }

  return (
    <Main>
      <div className='min-h-0 flex-1 overflow-auto px-4 py-4 sm:px-8 sm:py-8'>
        <CardStaggerContainer className='mx-auto flex w-full max-w-6xl flex-col gap-6 sm:gap-8'>
          <CardStaggerItem>
            <div className='flex flex-wrap items-center justify-between gap-3'>
              <h1 className='console-page-title text-2xl font-semibold tracking-tight sm:text-3xl'>
                {t('Submit a ticket')}
              </h1>
              <SupportConversation />
            </div>
          </CardStaggerItem>
          <CardStaggerItem>
            <div className='grid gap-4 sm:gap-6 lg:grid-cols-[minmax(0,1fr)_320px] lg:items-start'>
              <form onSubmit={handleFormSubmit} noValidate>
                <FieldGroup>
                  {!dispute && (
                    <Controller
                      control={control}
                      name='category'
                      render={({ field }) => (
                        <FieldSet>
                          <FieldLegend variant='label'>
                            {t('Request type')}
                          </FieldLegend>
                          <ToggleGroup
                            value={[field.value]}
                            onValueChange={(values) => {
                              const nextValue = values.find(
                                (value) => value !== field.value
                              ) as SupportTicketCategory | undefined
                              if (nextValue) field.onChange(nextValue)
                            }}
                            aria-label={t('Request type')}
                            spacing={2}
                            className='grid w-full grid-cols-2 gap-2 xl:grid-cols-3'
                          >
                            {categoryMeta.map((category) => (
                              <ToggleGroupItem
                                key={category.value}
                                value={category.value}
                                aria-description={t(category.descriptionKey)}
                                className='bg-muted/45 text-muted-foreground aria-pressed:bg-primary/10 aria-pressed:text-primary h-auto min-h-12 w-full min-w-0 justify-start gap-2 rounded-lg px-3 py-2 text-start [overflow-wrap:anywhere] whitespace-normal'
                              >
                                <HugeiconsIcon
                                  icon={category.icon}
                                  strokeWidth={1.8}
                                  className='size-4 shrink-0'
                                />
                                <span className='min-w-0 text-sm leading-snug font-medium whitespace-normal'>
                                  {t(category.labelKey)}
                                </span>
                              </ToggleGroupItem>
                            ))}
                          </ToggleGroup>
                          <FieldDescription aria-live='polite'>
                            {categoryMeta
                              .filter((item) => item.value === field.value)
                              .map((item) => t(item.descriptionKey))}
                          </FieldDescription>
                        </FieldSet>
                      )}
                    />
                  )}

                  {selectedCategory === 'bounty_dispute' ? (
                    <Controller
                      control={control}
                      name='disputeReason'
                      render={({ field }) => (
                        <FieldSet>
                          <FieldLegend variant='label'>
                            {t('Dispute reason')}
                          </FieldLegend>
                          <ToggleGroup
                            value={[field.value]}
                            onValueChange={(values) => {
                              const next = values.find(
                                (value) => value !== field.value
                              ) as BountyDisputeReason | undefined
                              if (next) field.onChange(next)
                            }}
                            aria-label={t('Dispute reason')}
                            variant='outline'
                            spacing={2}
                            className='grid w-full grid-cols-1 gap-2 sm:grid-cols-2'
                          >
                            {DISPUTE_REASON_META.map(([value, label]) => (
                              <ToggleGroupItem
                                key={value}
                                value={value}
                                className='h-auto min-h-11 justify-start px-3 py-2 text-start'
                              >
                                {t(label)}
                              </ToggleGroupItem>
                            ))}
                          </ToggleGroup>
                        </FieldSet>
                      )}
                    />
                  ) : null}

                  <div className='grid gap-5 sm:grid-cols-2'>
                    {selectedCategory !== 'bounty_dispute' ? (
                      <Field
                        data-invalid={errors.contactEmail ? true : undefined}
                      >
                        <FieldLabel htmlFor='support-contact-email'>
                          {t('Contact email')}
                        </FieldLabel>
                        <Input
                          id='support-contact-email'
                          type='email'
                          autoComplete='email'
                          aria-invalid={errors.contactEmail ? true : undefined}
                          {...register('contactEmail')}
                        />
                        <FieldError>
                          {errors.contactEmail?.message
                            ? t(errors.contactEmail.message)
                            : null}
                        </FieldError>
                      </Field>
                    ) : null}

                    <Field
                      className={
                        selectedCategory === 'bounty_dispute'
                          ? 'sm:col-span-2'
                          : undefined
                      }
                      data-invalid={errors.referenceId ? true : undefined}
                    >
                      <FieldLabel htmlFor='support-reference-id'>
                        {selectedCategory === 'bounty_dispute'
                          ? t('Bounty challenge ID')
                          : t('Reference ID (optional)')}
                      </FieldLabel>
                      <Input
                        id='support-reference-id'
                        aria-invalid={errors.referenceId ? true : undefined}
                        placeholder={
                          selectedCategory === 'bounty_dispute'
                            ? t('Numeric challenge ID')
                            : authenticated
                              ? t('Order ID, request ID, or log ID')
                              : t(
                                  'Include any relevant order or account reference.'
                                )
                        }
                        {...register('referenceId')}
                      />
                      <FieldDescription>
                        {selectedCategory === 'bounty_dispute'
                          ? t(
                              'The system automatically attaches the project, Issue, pull request, completion note, payment history, and mutual ratings.'
                            )
                          : t('This helps us find the relevant record faster.')}
                      </FieldDescription>
                      <FieldError>
                        {errors.referenceId?.message
                          ? t(errors.referenceId.message)
                          : null}
                      </FieldError>
                    </Field>
                  </div>

                  <Field data-invalid={errors.subject ? true : undefined}>
                    <FieldLabel htmlFor='support-subject'>
                      {t('Subject')}
                    </FieldLabel>
                    <Input
                      id='support-subject'
                      aria-invalid={errors.subject ? true : undefined}
                      placeholder={t('Briefly summarize your request')}
                      {...register('subject')}
                    />
                    <FieldError>
                      {errors.subject?.message
                        ? t(errors.subject.message)
                        : null}
                    </FieldError>
                  </Field>

                  <Field data-invalid={errors.details ? true : undefined}>
                    <FieldLabel htmlFor='support-details'>
                      {t('Details')}
                    </FieldLabel>
                    <Textarea
                      id='support-details'
                      rows={8}
                      aria-invalid={errors.details ? true : undefined}
                      placeholder={
                        authenticated
                          ? t(
                              'Describe the issue, what you expected, and what you already tried.'
                            )
                          : t('Describe what happened and when it occurred.')
                      }
                      className='min-h-40 resize-y'
                      {...register('details')}
                    />
                    <FieldError>
                      {errors.details?.message
                        ? t(errors.details.message)
                        : null}
                    </FieldError>
                  </Field>

                  <Alert>
                    <HugeiconsIcon
                      icon={InformationCircleIcon}
                      strokeWidth={2}
                    />
                    <AlertDescription>
                      {authenticated
                        ? t(
                            'Do not include passwords, full API keys, or payment card details.'
                          )
                        : t(
                            'Do not include passwords or payment card details.'
                          )}
                    </AlertDescription>
                  </Alert>

                  <div className='flex flex-col-reverse gap-2 sm:flex-row sm:justify-end'>
                    <Button
                      type='button'
                      variant='outline'
                      onClick={copyTicket}
                    >
                      <HugeiconsIcon
                        icon={Copy01Icon}
                        strokeWidth={2}
                        data-icon='inline-start'
                      />
                      {t('Copy request')}
                    </Button>
                    {selectedCategory === 'bounty_dispute' && (
                      <Button type='submit' disabled={submitting}>
                        <HugeiconsIcon
                          icon={MailSend01Icon}
                          strokeWidth={2}
                          data-icon='inline-start'
                        />
                        {t('Submit dispute ticket')}
                      </Button>
                    )}
                  </div>
                </FieldGroup>
              </form>

              <aside className='space-y-4 lg:sticky lg:top-6'>
                <h2 className='text-sm font-semibold'>
                  {t('Before you submit')}
                </h2>
                <ul className='text-muted-foreground space-y-3 text-sm leading-relaxed'>
                  <li>
                    {authenticated
                      ? t('Include the relevant order, request, or log ID.')
                      : t('Include any relevant order or account reference.')}
                  </li>
                  <li>
                    {authenticated
                      ? t(
                          'For technical issues, include the model, endpoint, timestamp, and error message.'
                        )
                      : t('Describe what happened and when it occurred.')}
                  </li>
                </ul>
              </aside>
            </div>
          </CardStaggerItem>
        </CardStaggerContainer>
      </div>
    </Main>
  )
}
