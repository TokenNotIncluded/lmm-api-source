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
import { useNavigate, useSearch } from '@tanstack/react-router'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionPageLayout } from '@/components/layout'
import { PageTransition } from '@/components/page-transition'
import { Skeleton } from '@/components/ui/skeleton'
import { EcosystemRouteShell } from '@/features/forge/ecosystem-route-shell'

import {
  MarketShareSection,
  ModelsSection,
  PulseSection,
  RankingsHero,
  UserUsageLeaderboard,
} from './components'
import { RankingLoadError } from './components/ranking-load-error'
import { useRankings } from './hooks/use-rankings'
import { useUserUsageRankings } from './hooks/use-user-usage-rankings'
import type { RankingPeriod } from './types'

const VALID_PERIODS = new Set<RankingPeriod>(['today', 'week', 'month', 'year'])

export function Rankings() {
  const { t } = useTranslation()
  const search = useSearch({ from: '/rankings/' })
  const navigate = useNavigate()

  const period: RankingPeriod = VALID_PERIODS.has(
    search.period as RankingPeriod
  )
    ? (search.period as RankingPeriod)
    : 'week'

  const handlePeriodChange = (next: RankingPeriod) => {
    navigate({
      to: '/rankings',
      search: (prev) => ({ ...prev, period: next }),
    })
  }

  return (
    <EcosystemRouteShell
      console={
        <SectionPageLayout>
          <SectionPageLayout.Title>{t('Rankings')}</SectionPageLayout.Title>
          <SectionPageLayout.Content>
            <div className='min-w-0'>
              <RankingsContent
                compact
                period={period}
                onPeriodChange={handlePeriodChange}
              />
            </div>
          </SectionPageLayout.Content>
        </SectionPageLayout>
      }
      public={
        <main className='mx-auto w-full max-w-7xl px-4 pt-6 pb-16 sm:px-8 sm:pt-10'>
          <RankingsContent
            compact={false}
            period={period}
            onPeriodChange={handlePeriodChange}
          />
        </main>
      }
    />
  )
}

export function RankingsContent({
  compact,
  period,
  onPeriodChange,
}: {
  compact: boolean
  period: RankingPeriod
  onPeriodChange: (period: RankingPeriod) => void
}) {
  const { t } = useTranslation()
  const [userLeaderboardOpen, setUserLeaderboardOpen] = useState(false)
  const rankingsQuery = useRankings(period)
  const userUsageRankingsQuery = useUserUsageRankings(
    period,
    userLeaderboardOpen
  )
  const snapshot = rankingsQuery.data?.data
  const hasModels =
    snapshot &&
    (snapshot.models.length > 0 || snapshot.models_history.points.length > 0)
  const hasVendors =
    snapshot &&
    (snapshot.vendors.length > 0 ||
      snapshot.vendor_share_history.points.length > 0)
  const hasMovement =
    snapshot &&
    (snapshot.top_movers.length > 0 || snapshot.top_droppers.length > 0)

  return (
    <PageTransition className='space-y-6 sm:space-y-8'>
      <RankingsHero
        period={period}
        onPeriodChange={onPeriodChange}
        compact={compact}
      />

      <UserUsageLeaderboard
        data={userUsageRankingsQuery.data?.data}
        isLoading={userUsageRankingsQuery.isLoading}
        error={userUsageRankingsQuery.error}
        onRetry={() => void userUsageRankingsQuery.refetch()}
        retrying={userUsageRankingsQuery.isFetching}
        open={userLeaderboardOpen}
        onOpenChange={setUserLeaderboardOpen}
      />

      {rankingsQuery.isLoading ? (
        <RankingsLoading />
      ) : rankingsQuery.isError || !snapshot ? (
        <RankingLoadError
          title={t('Unable to load rankings')}
          error={rankingsQuery.error}
          retrying={rankingsQuery.isFetching}
          onRetry={() => void rankingsQuery.refetch()}
        />
      ) : !hasModels && !hasVendors && !hasMovement ? (
        <p
          role='status'
          className='text-muted-foreground py-6 text-center text-sm'
        >
          {t('No recorded usage in this period')}
        </p>
      ) : (
        <>
          {hasModels && (
            <ModelsSection
              history={snapshot.models_history}
              rows={snapshot.models}
              period={period}
            />
          )}

          {hasVendors && (
            <MarketShareSection
              history={snapshot.vendor_share_history}
              rows={snapshot.vendors}
              period={period}
            />
          )}

          {hasMovement && (
            <PulseSection
              movers={snapshot.top_movers}
              droppers={snapshot.top_droppers}
            />
          )}
        </>
      )}
    </PageTransition>
  )
}

function RankingsLoading() {
  return (
    <div aria-busy='true' className='space-y-4'>
      <Skeleton className='h-5 w-32' />
      <Skeleton className='h-48 w-full rounded-lg sm:h-64' />
    </div>
  )
}
