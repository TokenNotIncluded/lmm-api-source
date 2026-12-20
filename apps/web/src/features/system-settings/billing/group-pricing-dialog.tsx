import { isAxiosError } from 'axios'
/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { z } from 'zod'

import { Dialog } from '@/components/dialog'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { usdToMicros } from '@/features/channels/components/native-model-draft'
import { getServerErrorMessage } from '@/lib/server-error-message'

import {
  GroupPreviewError,
  GroupReadbackError,
  type GroupEditor,
  type GroupChange,
} from './group-pricing-api'

const failureSchema = z.object({
  code: z.string(),
  data: z.object({ reference: z.string() }).optional(),
})

const referenceMessages = {
  routes: 'Remove the group from model routes and aliases first.',
  channels: 'Remove the group from channels first.',
  assistant: 'Change the assistant routing group first.',
  users: 'Remove active user access to this group first.',
  keys: 'Remove the group from unexpired API keys first.',
  auto_order: 'Remove the group from the default Auto routing order first.',
  limits: 'Remove the group from request limits first.',
} as const

export function GroupPricingDialog({
  editor,
  busy,
  onClose,
  onSave,
}: {
  editor: GroupEditor
  busy: boolean
  onClose: () => void
  onSave: (change: GroupChange) => Promise<void>
}) {
  const { t } = useTranslation()
  const [name, setName] = useState(
    editor.operation === 'create' ? '' : editor.displayName
  )
  const [amount, setAmount] = useState('1')
  const multiplierHelpId = useId()
  const [error, setError] = useState<string | null>(null)
  const [readbackFailed, setReadbackFailed] = useState(false)
  const title =
    editor.operation === 'create'
      ? t('Add group')
      : editor.operation === 'rename'
        ? t('Rename group')
        : editor.operation === 'set_enabled'
          ? editor.enabled
            ? t('Enable {{name}}?', { name: editor.displayName })
            : t('Disable {{name}}?', { name: editor.displayName })
          : t('Delete group')
  const multiplier = usdToMicros(amount.trim().replace(/^\./, '0.'))
  const invalidMultiplier = multiplier === null || multiplier > 1_000_000_000

  function describeError(cause: unknown) {
    if (cause instanceof GroupPreviewError || cause instanceof z.ZodError) {
      return t('Failed to save')
    }
    if (cause instanceof GroupReadbackError) {
      setReadbackFailed(true)
      return t('Group change was saved. Reload the page to verify it.')
    }
    const result = failureSchema.safeParse(
      isAxiosError(cause) ? cause.response?.data : cause
    )
    if (!result.success) {
      return getServerErrorMessage(cause) ?? t('Failed to save')
    }
    const { code, data } = result.data
    if (code === 'ROUTING_GROUP_EXISTS') {
      return t('Group ID already exists.')
    }
    if (code === 'ROUTING_GROUP_MISSING') {
      return t('Group no longer exists.')
    }
    if (code === 'CHANNEL_VERSION_CONFLICT') {
      return t('Configuration changed. Reload before saving.')
    }
    if (code === 'CHANNEL_CONTROL_INVALID' && editor.operation === 'create') {
      return t('Enter a valid group ID and multiplier.')
    }
    if (code === 'ROUTING_GROUP_IN_USE' && data?.reference) {
      const key = data.reference as keyof typeof referenceMessages
      if (Object.hasOwn(referenceMessages, key)) {
        return t(referenceMessages[key])
      }
    }
    return getServerErrorMessage(cause) ?? t('Failed to save')
  }

  const value = name.trim()
  const displayNameTooLong = new TextEncoder().encode(value).length > 128
  const invalid =
    editor.operation === 'create'
      ? !value ||
        [...value].length > 64 ||
        /\s/u.test(value) ||
        invalidMultiplier
      : editor.operation === 'rename' &&
        (!value || value === editor.displayName || displayNameTooLong)

  async function submit() {
    if (invalid || busy || readbackFailed) {
      return
    }
    setError(null)
    try {
      if (editor.operation === 'create' && multiplier !== null) {
        await onSave({
          operation: 'create',
          group: value,
          multiplier_ppm: multiplier,
        })
      } else if (editor.operation === 'rename') {
        await onSave({
          operation: 'rename',
          group: editor.group,
          display_name: value,
        })
      } else if (editor.operation === 'set_enabled') {
        await onSave({
          operation: 'set_enabled',
          group: editor.group,
          enabled: editor.enabled,
        })
      } else if (editor.operation === 'delete') {
        await onSave({ operation: 'delete', group: editor.group })
      }
    } catch (cause) {
      setError(describeError(cause))
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) {
          onClose()
        }
      }}
      title={title}
      showCloseButton={!busy}
      description={
        editor.operation === 'create'
          ? t('Use a unique group ID with up to 64 characters and no spaces.')
          : editor.operation === 'rename'
            ? t('API keys and routing use the group ID.')
            : editor.operation === 'set_enabled'
              ? t(
                  'Review these changes before they apply to new requests. Existing price snapshots remain unchanged.'
                )
              : t('Delete group “{{name}}”? Past charges are kept.', {
                  name: editor.displayName,
                })
      }
    >
      <form
        className='space-y-4'
        onSubmit={(event) => {
          event.preventDefault()
          void submit()
        }}
      >
        {editor.operation !== 'create' && (
          <div className='space-y-1 text-sm'>
            <span className='text-muted-foreground'>{t('Group ID')}</span>
            <p className='font-mono break-all'>{editor.group}</p>
          </div>
        )}
        {(editor.operation === 'create' || editor.operation === 'rename') && (
          <label className='block space-y-1 text-sm'>
            <span>
              {editor.operation === 'create'
                ? t('Group ID')
                : t('Display name')}
            </span>
            <Input
              autoFocus
              value={name}
              onChange={(event) => setName(event.target.value)}
              maxLength={128}
              aria-invalid={editor.operation === 'rename' && displayNameTooLong}
              disabled={busy}
              required
            />
            {editor.operation === 'rename' && displayNameTooLong && (
              <span className='text-destructive'>
                {t('Display name must fit within 128 UTF-8 bytes.')}
              </span>
            )}
          </label>
        )}
        {editor.operation === 'create' && (
          <label className='block space-y-1 text-sm'>
            <span>{t('Group multiplier')}</span>
            <Input
              inputMode='decimal'
              aria-label={t('Group multiplier')}
              aria-describedby={multiplierHelpId}
              aria-invalid={invalidMultiplier}
              value={amount}
              onChange={(event) => setAmount(event.target.value)}
              disabled={busy}
              required
            />
            <span
              id={multiplierHelpId}
              className={
                invalidMultiplier ? 'text-destructive' : 'text-muted-foreground'
              }
            >
              {t('Enter 0 to 1000 with up to six decimal places.')}
            </span>
          </label>
        )}
        {error && (
          <Alert variant='destructive' role='alert'>
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}
        <div className='flex justify-end gap-2'>
          <Button
            type='button'
            variant='ghost'
            disabled={busy}
            onClick={onClose}
          >
            {t('Cancel')}
          </Button>
          <Button
            type='submit'
            variant={
              editor.operation === 'delete' ||
              (editor.operation === 'set_enabled' && !editor.enabled)
                ? 'destructive'
                : 'default'
            }
            disabled={invalid || busy || readbackFailed}
          >
            {editor.operation === 'delete'
              ? t('Delete')
              : editor.operation === 'set_enabled'
                ? editor.enabled
                  ? t('Enable')
                  : t('Disable')
                : t('Save')}
          </Button>
        </div>
      </form>
    </Dialog>
  )
}
