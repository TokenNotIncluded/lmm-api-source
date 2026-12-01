/*
Copyright (C) 2026 LIghtJUNction
SPDX-License-Identifier: AGPL-3.0-or-later
*/
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Field, FieldGroup, FieldLabel } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { useAuthStore } from '@/stores/auth-store'

import { marketAPI, type MarketConfig } from './api'
import { useMarketTranslation as useTranslation } from './provider-i18n'

export function MarketSettings({ config }: { config: MarketConfig }) {
  const { t } = useTranslation()
  const cache = useQueryClient()
  const userID = useAuthStore((state) => state.auth.user?.id)
  const [enabled, setEnabled] = useState(config.enabled)
  const [fee, setFee] = useState(String(config.fee_bps / 100))
  const [recipient, setRecipient] = useState(
    String(config.recipient_id || userID || '')
  )
  const save = useMutation({
    retry: false,
    mutationFn: () => {
      const bps = Math.round(Number(fee) * 100),
        id = Number(recipient)
      if (
        !Number.isSafeInteger(bps) ||
        bps < 0 ||
        bps > 10000 ||
        !Number.isSafeInteger(id) ||
        id <= 0
      ) {
        throw new Error('Invalid settings')
      }
      return marketAPI.configure({ enabled, fee_bps: bps, recipient_id: id })
    },
    onSuccess: () => {
      void cache.invalidateQueries({ queryKey: ['tool-market'] })
      void cache.invalidateQueries({ queryKey: ['market-ai-reviews'] })
    },
  })
  return (
    <section className='max-w-xl space-y-4 border-t pt-6'>
      <h3 className='font-semibold'>{t('Market settings')}</h3>
      <p className='text-muted-foreground text-sm'>
        {t(
          'Successful calls transfer the fee to this super administrator account and the remainder directly to the author.'
        )}
      </p>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <FieldGroup>
          <Field>
            <FieldLabel htmlFor='market-enabled'>{t('New calls')}</FieldLabel>
            <select
              id='market-enabled'
              className='border-input bg-background h-9 rounded-md border px-3 text-sm'
              value={enabled ? 'enabled' : 'paused'}
              onChange={(e) => setEnabled(e.target.value === 'enabled')}
            >
              <option value='paused'>{t('Paused')}</option>
              <option value='enabled'>{t('Enabled')}</option>
            </select>
          </Field>
          <Field>
            <FieldLabel htmlFor='market-fee'>
              {t('Platform fee (%)')}
            </FieldLabel>
            <Input
              id='market-fee'
              type='number'
              min={0}
              max={100}
              step={0.01}
              required
              value={fee}
              onChange={(e) => setFee(e.target.value)}
            />
          </Field>
          <Field>
            <FieldLabel htmlFor='market-recipient'>
              {t('Super administrator account ID')}
            </FieldLabel>
            <Input
              id='market-recipient'
              type='number'
              min={1}
              required
              value={recipient}
              onChange={(e) => setRecipient(e.target.value)}
            />
          </Field>
          {save.isError && (
            <p role='alert' className='text-destructive text-sm'>
              {t(
                'Settings could not be saved. Check the fee and recipient account.'
              )}
            </p>
          )}
          <Button type='submit' disabled={save.isPending}>
            {t('Confirm market settings')}
          </Button>
        </FieldGroup>
      </form>
    </section>
  )
}
