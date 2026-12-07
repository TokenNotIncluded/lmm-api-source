/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { createFileRoute } from '@tanstack/react-router'
import { useTranslation } from 'react-i18next'

export const Route = createFileRoute('/_authenticated/forum/')({
  component: ForumPage,
})

function ForumPage() {
  const { t } = useTranslation()
  return (
    <iframe
      className='min-h-0 w-full flex-1 border-0'
      src='https://lightjunction.github.io/gitforum/'
      title={t('Forum')}
      referrerPolicy='no-referrer'
      sandbox='allow-top-navigation-by-user-activation'
    />
  )
}
