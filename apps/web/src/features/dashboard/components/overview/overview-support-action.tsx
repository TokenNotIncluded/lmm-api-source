/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { Link } from '@tanstack/react-router'
import { CircleHelp } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import type { moduleNavigationState } from '@/lib/runtime-capabilities'

export function OverviewSupportAction({
  state,
}: {
  state: ReturnType<typeof moduleNavigationState>
}) {
  const { t } = useTranslation()
  const unavailable = state === 'unknown' || state === 'unavailable'
  const reason =
    state === 'unknown' ? t('Capability unknown') : t('Capability unavailable')

  if (unavailable) {
    return (
      <Button
        variant='outline'
        className='min-h-11'
        disabled
        title={reason}
        aria-label={t('Customer Support') + ' · ' + reason}
      >
        <CircleHelp aria-hidden='true' />
        {t('Customer Support')}
      </Button>
    )
  }

  return (
    <Button
      variant='outline'
      className='min-h-11'
      render={<Link to='/support' />}
    >
      <CircleHelp aria-hidden='true' />
      {t('Customer Support')}
    </Button>
  )
}
