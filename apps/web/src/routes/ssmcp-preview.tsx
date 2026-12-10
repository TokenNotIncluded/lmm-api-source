/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { Link, createFileRoute } from '@tanstack/react-router'
import { useTranslation } from 'react-i18next'

import { buttonVariants } from '@/components/ui/button'
import { RelayHome } from '@/features/ssmcp/relay-home'

export const Route = createFileRoute('/ssmcp-preview')({
  component: RelayPreview,
  head: () => ({ meta: [{ name: 'robots', content: 'noindex' }] }),
})

function RelayPreview() {
  const { t } = useTranslation()
  return (
    <RelayHome
      homePath='/ssmcp-preview'
      headerAction={
        <Link
          to='/'
          reloadDocument
          className={buttonVariants({ variant: 'ghost', size: 'sm' })}
        >
          {t('Back to global edition')}
        </Link>
      }
    />
  )
}
