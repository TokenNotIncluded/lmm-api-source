/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'

import { Dialog } from '@/components/dialog'
import {
  NativePolicySection,
  type PolicyFormProps,
} from '@/features/system-settings/models/native-policy-section'

import { OverrideForm, type ChannelRules } from './native-channel-override-form'

export function NativeChannelOverridesDialog({
  id,
  anthropic = false,
  onClose,
  onPublished,
}: {
  id: number
  anthropic?: boolean
  onClose: () => void
  onPublished: () => void
}) {
  const { t } = useTranslation()
  const Editor = useMemo(
    () => (props: PolicyFormProps<ChannelRules>) => (
      <OverrideForm id={id} anthropic={anthropic} {...props} />
    ),
    [id, anthropic]
  )
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose()
      }}
      title={`${t('Override Rules')} · #${id}`}
    >
      <NativePolicySection
        name='channel_overrides'
        draft={{} as ChannelRules}
        editor={Editor}
        project={(value) => ({
          channel_overrides: { [id]: value[id] ?? null },
        })}
        onPublished={onPublished}
      />
    </Dialog>
  )
}
