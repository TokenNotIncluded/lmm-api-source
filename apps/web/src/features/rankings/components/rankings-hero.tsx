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
import { useTranslation } from 'react-i18next'

import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs'

import type { RankingPeriod } from '../types'

const PERIODS: { id: RankingPeriod; labelKey: string }[] = [
  { id: 'today', labelKey: 'Today' },
  { id: 'week', labelKey: 'Week' },
  { id: 'month', labelKey: 'Month' },
  { id: 'year', labelKey: 'Year' },
]

type RankingsHeroProps = {
  period: RankingPeriod
  onPeriodChange: (period: RankingPeriod) => void
  compact?: boolean
}

export function RankingsHero(props: RankingsHeroProps) {
  const { t } = useTranslation()
  return (
    <div className='flex min-w-0 flex-wrap items-center justify-between gap-x-6 gap-y-3'>
      {!props.compact && (
        <h1 className='text-2xl leading-tight font-semibold tracking-tight sm:text-3xl'>
          {t('Rankings')}
        </h1>
      )}
      <Tabs
        value={props.period}
        onValueChange={(value) => {
          const next = PERIODS.find(({ id }) => value === id)
          if (next) props.onPeriodChange(next.id)
        }}
      >
        <TabsList variant='navigation' aria-label={t('Period')}>
          {PERIODS.map(({ id, labelKey }) => (
            <TabsTrigger key={id} value={id} className='min-w-11'>
              {t(labelKey)}
            </TabsTrigger>
          ))}
        </TabsList>
      </Tabs>
    </div>
  )
}
