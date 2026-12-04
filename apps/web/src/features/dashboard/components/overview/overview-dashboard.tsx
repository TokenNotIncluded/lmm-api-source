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
/*
Copyright (C) 2026 LIghtJUNction
*/
import { Link } from '@tanstack/react-router'
import { ArrowUpRight, BookOpen, KeyRound, ScrollText } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'

import './overview-dashboard.css'
import { AccountStatus } from '@/features/onboarding/account-status'
import { LatestRequestCard } from '@/features/onboarding/latest-request-card'
import { ROLE } from '@/lib/roles'
import { cn } from '@/lib/utils'
import { useAuthStore } from '@/stores/auth-store'

import { useDashboardContentVisibility } from '../../hooks/use-status-data'
import { AdminSiteStatisticsPanel } from './admin-site-statistics'
import { AnnouncementsPanel } from './announcements-panel'
import { ApiInfoPanel } from './api-info-panel'
import { FAQPanel } from './faq-panel'
import { OverviewGreeting } from './overview-greeting'
import { OverviewUsageCharts } from './overview-usage-charts'
import { PerformanceHealthPanel } from './performance-health-panel'
import { SummaryCards } from './summary-cards'
import { UptimePanel } from './uptime-panel'

export function OverviewDashboard() {
  const { t } = useTranslation()
  const user = useAuthStore((state) => state.auth.user)
  const {
    apiInfo: showApiInfoPanel,
    announcements: showAnnouncementsPanel,
    faq: showFAQPanel,
    uptimeKuma: showUptimePanel,
  } = useDashboardContentVisibility()
  const isAdmin = Boolean(user?.role && user.role >= ROLE.ADMIN)
  const showLeftContentPanels =
    isAdmin || showApiInfoPanel || showAnnouncementsPanel || showFAQPanel
  const showContentPanels = showLeftContentPanels || showUptimePanel

  return (
    <div className='dashboard-editorial overview-dashboard'>
      <div className='overview-intro'>
        <OverviewGreeting />
        <nav className='overview-quick-actions' aria-label={t('Quick actions')}>
          <Button className='min-h-11' render={<Link to='/keys' />}>
            <KeyRound aria-hidden='true' />
            {t('API Keys')}
            <ArrowUpRight data-icon='inline-end' aria-hidden='true' />
          </Button>
          <Button
            variant='ghost'
            className='min-h-11'
            render={<Link to='/developers' />}
          >
            <BookOpen aria-hidden='true' />
            {t('Developers')}
          </Button>
          <Button
            variant='ghost'
            className='min-h-11'
            render={
              <Link to='/usage-logs/$section' params={{ section: 'common' }} />
            }
          >
            <ScrollText aria-hidden='true' />
            {t('Usage Logs')}
          </Button>
        </nav>
      </div>
      <SummaryCards />
      <OverviewUsageCharts />
      {!isAdmin && <LatestRequestCard />}
      {isAdmin && <AdminSiteStatisticsPanel />}

      {showContentPanels && (
        <div
          className={cn(
            'overview-support-grid',
            showLeftContentPanels &&
              showUptimePanel &&
              'overview-support-with-uptime'
          )}
        >
          {showLeftContentPanels && (
            <div
              className={cn(
                'overview-support-main',
                (showApiInfoPanel || showAnnouncementsPanel || showFAQPanel) &&
                  'overview-support-with-panels'
              )}
            >
              {isAdmin && (
                <div className='col-span-full'>
                  <PerformanceHealthPanel />
                </div>
              )}
              {showApiInfoPanel && (
                <div>
                  <ApiInfoPanel />
                </div>
              )}
              {showAnnouncementsPanel && (
                <div>
                  <AnnouncementsPanel />
                </div>
              )}
              {showFAQPanel && (
                <div>
                  <FAQPanel />
                </div>
              )}
            </div>
          )}
          {showUptimePanel && (
            <div>
              <UptimePanel />
            </div>
          )}
        </div>
      )}
      {!isAdmin && <AccountStatus />}
    </div>
  )
}
