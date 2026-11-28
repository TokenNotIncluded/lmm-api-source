/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Dialog } from '@/components/dialog'
import { LoadingState } from '@/components/loading-state'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { getServerErrorMessage } from '@/lib/server-error-message'

import {
  changeNativeKey,
  getNativeKeys,
  type NativeKeyList,
  type NativeKeyOperation,
  type NativeRoutingScope,
} from '../../native-api'

export function NativeKeyManageDialog({
  open,
  onOpenChange,
  scope,
  channelId,
  channelName,
  writable = true,
  bulkImportAllowed = false,
  onChanged,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  scope: NativeRoutingScope
  channelId: number
  channelName: string
  writable?: boolean
  bulkImportAllowed?: boolean
  onChanged?: () => void
}) {
  const { t } = useTranslation()
  const [keys, setKeys] = useState<NativeKeyList | null>(null)
  const [busy, setBusy] = useState(false)
  const pending = useRef(false)
  const [error, setError] = useState<string | null>(null)
  const [label, setLabel] = useState('')
  const [secret, setSecret] = useState('')
  const [batch, setBatch] = useState(false)
  const [batchSecrets, setBatchSecrets] = useState('')
  const [imported, setImported] = useState<number | null>(null)
  const [confirmation, setConfirmation] = useState<string | null>(null)
  const listedActiveKey = keys?.keys.find(
    ({ reference }) =>
      reference.id === keys.active_reference.id &&
      reference.revision === keys.active_reference.revision
  )

  async function load() {
    setError(null)
    try {
      setKeys(await getNativeKeys(scope, channelId))
    } catch (cause) {
      setKeys(null)
      setError(
        getServerErrorMessage(cause) ??
          (cause instanceof Error ? cause.message : t('Failed to load'))
      )
    }
  }
  useEffect(() => {
    setLabel('')
    setSecret('')
    setBatchSecrets('')
    setBatch(false)
    setImported(null)
    setConfirmation(null)
    if (open) {
      setKeys(null)
      void load()
    }
    // The parent keys this dialog by channel and administrative session.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, channelId])
  useEffect(() => {
    if (!bulkImportAllowed) {
      setBatch(false)
      setBatchSecrets('')
      setImported(null)
    }
  }, [bulkImportAllowed])

  async function change(operation: NativeKeyOperation) {
    if (
      !writable ||
      !keys ||
      pending.current ||
      (operation.operation === 'add_many' && !bulkImportAllowed)
    ) {
      return
    }
    pending.current = true
    setBusy(true)
    setError(null)
    setImported(null)
    setConfirmation(null)
    // Submitted credentials never survive an uncertain mutation for blind replay.
    setSecret('')
    setBatchSecrets('')
    try {
      const receipt = await changeNativeKey(
        scope,
        channelId,
        keys.version,
        operation
      )
      setImported(
        operation.operation === 'add_many'
          ? (receipt.imported_count ?? null)
          : null
      )
      setLabel('')
      setSecret('')
      setBatchSecrets('')
      setKeys(await getNativeKeys(scope, channelId))
      onChanged?.()
    } catch (cause) {
      setError(
        getServerErrorMessage(cause) ??
          (cause instanceof Error ? cause.message : t('Operation failed'))
      )
      try {
        setKeys(await getNativeKeys(scope, channelId))
      } catch {
        // Keep the mutation error visible when the recovery read also fails.
      }
    } finally {
      pending.current = false
      setBusy(false)
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) {
          setLabel('')
          setSecret('')
          setBatchSecrets('')
          setImported(null)
        }
        onOpenChange(nextOpen)
      }}
      title={t('Multi-Key Management')}
      description={`${channelName} · ${t('Manage multi-key status and configuration for this channel')}`}
      contentClassName='sm:max-w-3xl'
      descriptionClassName='[overflow-wrap:anywhere]'
      bodyClassName='space-y-4'
    >
      {!writable && (
        <Alert role='status'>
          <AlertDescription>
            {t(
              'Capability information is not current. Refresh before making changes.'
            )}
          </AlertDescription>
        </Alert>
      )}
      {error && (
        <Alert variant='destructive' role='alert'>
          <AlertDescription>
            <p>{error}</p>
            <Button
              type='button'
              variant='outline'
              className='mt-2 min-h-11'
              disabled={busy}
              onClick={() => void load()}
            >
              {t('Retry')}
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {!keys ? (
        error ? null : (
          <LoadingState />
        )
      ) : (
        <>
          <div className='flex items-center gap-2'>
            <Checkbox
              id={`native-key-polling-${channelId}`}
              checked={keys.polling}
              disabled={busy || !writable}
              onCheckedChange={(checked) => {
                if (typeof checked === 'boolean') {
                  void change({ operation: 'set_polling', enabled: checked })
                }
              }}
            />
            <Label htmlFor={`native-key-polling-${channelId}`}>
              {t('Polling')}
            </Label>
          </div>
          <section aria-label={t('API Keys')}>
            <h3 className='text-sm font-medium'>{t('API Keys')}</h3>
            {!listedActiveKey && (
              <div className='border-b py-4 last:border-b-0'>
                <p>{t('Configured API key')}</p>
                <KeyPreview preview={keys.active_key_preview} />
                <p className='text-muted-foreground text-xs'>
                  {keys.active_reference.id} / {keys.active_reference.revision} ·{' '}
                  {t('Active')}
                </p>
              </div>
            )}
            {keys.keys.map((key) => {
              const active = key === listedActiveKey
              const id = `key-${key.reference.id}-${key.reference.revision}`
              return (
                <div
                  key={id}
                  className='flex min-w-0 flex-wrap items-center justify-between gap-3 border-b py-4 last:border-b-0'
                >
                  <div className='min-w-0'>
                    <p className='[overflow-wrap:anywhere]'>{key.label}</p>
                    <KeyPreview
                      preview={
                        key.key_preview ??
                        (active ? keys.active_key_preview : null)
                      }
                    />
                    <p className='text-muted-foreground text-xs'>
                      {key.reference.id} / {key.reference.revision} ·{' '}
                      {keys.polling
                        ? key.enabled
                          ? t('Enabled')
                          : t('Disabled')
                        : active
                          ? t('Active')
                          : t('Standby')}
                      {keys.polling && active && ` · ${t('Active')}`}
                    </p>
                  </div>
                  <div className='flex flex-wrap gap-2'>
                    <Button
                      type='button'
                      variant='outline'
                      className='min-h-11'
                      disabled={
                        busy ||
                        !writable ||
                        (active && (key.enabled || !keys.polling))
                      }
                      onClick={() =>
                        void change(
                          keys.polling
                            ? {
                                operation: 'set_enabled',
                                reference: key.reference,
                                enabled: !key.enabled,
                              }
                            : {
                                operation: 'activate',
                                reference: key.reference,
                              }
                        )
                      }
                    >
                      {keys.polling
                        ? key.enabled
                          ? t('Disable')
                          : t('Enable')
                        : t('Set as active key')}
                    </Button>
                    <Button
                      type='button'
                      variant={confirmation === id ? 'destructive' : 'outline'}
                      className='min-h-11'
                      disabled={busy || !writable || active}
                      onClick={() => {
                        if (confirmation === id) {
                          void change({
                            operation: 'remove',
                            reference: key.reference,
                          })
                        } else {
                          setConfirmation(id)
                        }
                      }}
                    >
                      {confirmation === id ? t('Confirm delete') : t('Delete')}
                    </Button>
                  </div>
                </div>
              )
            })}
          </section>
          <section
            className='space-y-4 border-t pt-5'
            aria-label={t('Add API keys')}
          >
            <h3 className='text-sm font-medium'>{t('Add API keys')}</h3>
            <div
              className='flex flex-wrap gap-2'
              role='group'
              aria-label={t('API key creation mode')}
            >
              <Button
                type='button'
                variant={batch ? 'ghost' : 'secondary'}
                className='min-h-11'
                aria-pressed={!batch}
                disabled={busy}
                onClick={() => {
                  setBatch(false)
                  setBatchSecrets('')
                  setImported(null)
                }}
              >
                {t('Single key')}
              </Button>
              {bulkImportAllowed && (
                <Button
                  type='button'
                  variant={batch ? 'secondary' : 'ghost'}
                  className='min-h-11'
                  aria-pressed={batch}
                  disabled={busy || !writable}
                  onClick={() => {
                    setBatch(true)
                    setSecret('')
                    setImported(null)
                  }}
                >
                  {t('Batch import')}
                </Button>
              )}
            </div>
            {imported !== null && (
              <p role='status' className='text-sm'>
                {t('Imported: {{number}}', { number: imported })}
              </p>
            )}
            <form
              autoComplete='off'
              className='grid min-w-0 gap-4 sm:grid-cols-2'
              onSubmit={(event) => {
                event.preventDefault()
                if (!writable || !label.trim()) return
                if (batch) {
                  if (!bulkImportAllowed) return
                  const values = batchSecrets
                    .split(/\r?\n/)
                    .map((value) => value.trim())
                    .filter(Boolean)
                  if (
                    values.length < 1 ||
                    values.length > 100 ||
                    new Set(values).size !== values.length
                  ) {
                    setError(t('Enter 1 to 100 different keys, one per line.'))
                    return
                  }
                  void change({
                    operation: 'add_many',
                    keys: values.map((value, index) => ({
                      label: `${label.trim()} ${index + 1}`,
                      secret: value,
                    })),
                    polling: keys.polling,
                  })
                } else {
                  if (!secret) return
                  void change({
                    operation: 'add',
                    label: label.trim(),
                    secret,
                    activate: false,
                  })
                }
              }}
            >
              <label className='block min-w-0 space-y-2'>
                <span className='text-sm'>
                  {batch ? t('Name prefix') : t('Key label')}
                </span>
                <Input
                  className='dark:bg-background min-h-11'
                  name='channel-key-label'
                  autoComplete='off'
                  value={label}
                  maxLength={batch ? 124 : 128}
                  required
                  disabled={busy}
                  onChange={(event) => setLabel(event.target.value)}
                />
              </label>
              {batch ? (
                <label className='block min-w-0 space-y-2 sm:col-span-2'>
                  <span className='text-sm'>{t('API Keys')}</span>
                  <Textarea
                    className='dark:bg-background min-h-40 font-mono text-sm'
                    name='channel-api-keys'
                    autoComplete='off'
                    spellCheck={false}
                    value={batchSecrets}
                    required
                    disabled={busy}
                    onChange={(event) => setBatchSecrets(event.target.value)}
                  />
                  <span className='text-muted-foreground block text-sm'>
                    {t('Enter 1 to 100 different keys, one per line.')}
                  </span>
                </label>
              ) : (
                <label className='block min-w-0 space-y-2'>
                  <span className='text-sm'>{t('API key')}</span>
                  <Input
                    className='dark:bg-background min-h-11'
                    type='password'
                    name='channel-api-key'
                    autoComplete='new-password'
                    autoCapitalize='none'
                    spellCheck={false}
                    value={secret}
                    required
                    disabled={busy}
                    onChange={(event) => setSecret(event.target.value)}
                  />
                </label>
              )}
              <div className='flex flex-wrap gap-2 sm:col-span-2'>
                <Button
                  type='submit'
                  className='min-h-11'
                  disabled={busy || !writable}
                >
                  {batch ? t('Import keys') : t('Add')}
                </Button>
                <Button
                  type='button'
                  variant='ghost'
                  className='min-h-11'
                  disabled={busy}
                  onClick={() => {
                    setSecret('')
                    setBatchSecrets('')
                    setLabel('')
                    setImported(null)
                  }}
                >
                  {t('Clear')}
                </Button>
              </div>
            </form>
          </section>
        </>
      )}
    </Dialog>
  )
}

function KeyPreview({ preview }: { preview?: string | null }) {
  const { t } = useTranslation()
  return preview ? (
    <code dir='ltr' className='block font-mono text-sm [overflow-wrap:anywhere]'>
      {preview}
    </code>
  ) : (
    <p className='text-muted-foreground text-sm'>{t('Key preview unavailable')}</p>
  )
}
