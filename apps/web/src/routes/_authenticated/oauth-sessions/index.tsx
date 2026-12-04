/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { createFileRoute, Link } from '@tanstack/react-router'
import { useTranslation } from 'react-i18next'

import { SectionPageLayout } from '@/components/layout'
import { Button } from '@/components/ui/button'
import { OAuthGrantsCard } from '@/features/profile/components/oauth-grants-card'

export const Route = createFileRoute('/_authenticated/oauth-sessions/')({
  component: OAuthSessions,
})

function OAuthSessions() {
  const { t } = useTranslation()
  return (
    <SectionPageLayout>
      <SectionPageLayout.Title>
        {t('OAuth client sessions')}
      </SectionPageLayout.Title>
      <SectionPageLayout.Actions>
        <Button variant='outline' render={<Link to='/developers' />}>
          {t('Integration guide')}
        </Button>
      </SectionPageLayout.Actions>
      <SectionPageLayout.Content>
        <p className='text-muted-foreground text-sm'>
          {t(
            'Sign in to LMM API from a supported OAuth client to call AI models without creating or pasting an API key.'
          )}
        </p>
        <OAuthGrantsCard />
      </SectionPageLayout.Content>
    </SectionPageLayout>
  )
}
