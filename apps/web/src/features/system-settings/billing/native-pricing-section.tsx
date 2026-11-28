/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useTranslation } from 'react-i18next'

import { ErrorState } from '@/components/error-state'
import { LoadingState } from '@/components/loading-state'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { useRuntimeCapabilities } from '@/context/runtime-capabilities-context'
import { useChannelOps } from '@/features/channels/use-channel-ops'
import { readNativeUsersScope } from '@/features/native-users/access'
import { useCapabilityFreshness } from '@/hooks/use-capability-freshness'
import { getServerErrorMessage } from '@/lib/server-error-message'
import { useAuthStore } from '@/stores/auth-store'

import { NativePricingManagement } from './native-pricing-management'

/** Prices belong to the published routing release, not the legacy options API. */
export function NativePricingSection({
  initialMode,
  groupWorkspace,
}: {
  initialMode?: string
  groupWorkspace?: boolean
}) {
  const { t } = useTranslation()
  const auth = useAuthStore((state) => state.auth)
  const scope = readNativeUsersScope(auth)
  const runtime = useRuntimeCapabilities()
  const localQuery = useChannelOps(!runtime)
  const query = runtime?.channels ?? localQuery
  const phase = useCapabilityFreshness(query)

  if (!scope) {
    return (
      <Alert variant='destructive' role='alert'>
        <AlertDescription>
          {t('Administrator access required')}
        </AlertDescription>
      </Alert>
    )
  }
  if (query.isLoading) return <LoadingState />
  if (query.isError && !query.data) {
    return (
      <ErrorState
        description={
          getServerErrorMessage(query.error) ?? t('Failed to load data')
        }
        onRetry={() => void query.refetch()}
      />
    )
  }
  if (phase !== 'fresh') {
    return (
      <Alert role='status'>
        <AlertDescription className='space-y-3'>
          <p>
            {t(
              'Capability information is not current. Refresh before making changes.'
            )}
          </p>
          <Button
            type='button'
            variant='outline'
            disabled={query.isFetching}
            onClick={() => void query.refetch()}
          >
            {t('Refresh capabilities')}
          </Button>
        </AlertDescription>
      </Alert>
    )
  }
  if (query.data?.data?.native_configuration !== true) {
    return (
      <p className='text-muted-foreground text-sm' role='status'>
        {t('Capability unavailable')}
      </p>
    )
  }
  return (
    <NativePricingManagement
      initialMode={initialMode}
      groupWorkspace={groupWorkspace}
    />
  )
}
