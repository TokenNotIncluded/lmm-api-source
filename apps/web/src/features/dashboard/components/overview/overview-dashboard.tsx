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
import { BookOpen, KeyRound, ScrollText } from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'

import './overview-dashboard.css'
import { useRuntimeCapabilities } from '@/context/runtime-capabilities-context'
import { LatestRequestCard } from '@/features/onboarding/latest-request-card'
import { ROLE } from '@/lib/roles'
import { moduleNavigationState } from '@/lib/runtime-capabilities'
import { cn } from '@/lib/utils'
import { useAuthStore } from '@/stores/auth-store'

import { useDashboardContentVisibility } from '../../hooks/use-status-data'
import { AdminSiteStatisticsPanel } from './admin-site-statistics'
import { AnnouncementsPanel } from './announcements-panel'
import { ApiInfoPanel } from './api-info-panel'
import { FAQPanel } from './faq-panel'
import { OverviewGreeting } from './overview-greeting'
import { OverviewSupportAction } from './overview-support-action'
import { OverviewUsageCharts } from './overview-usage-charts'
import { PerformanceHealthPanel } from './performance-health-panel'
import { SummaryCards } from './summary-cards'
import { UptimePanel } from './uptime-panel'

export function OverviewDashboard() {
  const { t } = useTranslation()
  const user = useAuthStore((state) => state.auth.user)
  const runtime = useRuntimeCapabilities()
  const supportState = runtime?.hasPluginInventoryAccess
    ? moduleNavigationState('/support', runtime.plugins)
    : 'unaffected'
  const {
    greetingPreferences,
    apiInfo: showApiInfoPanel,
    announcements: showAnnouncementsPanel,
    faq: showFAQPanel,
    uptimeKuma: showUptimePanel,
  } = useDashboardContentVisibility()
  const isAdmin = Boolean(user?.role && user.role >= ROLE.ADMIN)
  const panels = [
    showApiInfoPanel && <ApiInfoPanel key='api' />,
    showAnnouncementsPanel && <AnnouncementsPanel key='announcements' />,
    showFAQPanel && <FAQPanel key='faq' />,
  ].filter(Boolean)
  const showMainPanels = isAdmin || panels.length > 0

  return (
    <div className='dashboard-editorial overview-dashboard'>
      <div className='overview-intro'>
        <OverviewGreeting preferencesEnabled={greetingPreferences} />
        <nav className='overview-quick-actions' aria-label={t('Quick actions')}>
          <Button className='min-h-11' render={<Link to='/keys' />}>
            <KeyRound aria-hidden='true' />
            {t('API Keys')}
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
          <OverviewSupportAction state={supportState} />
        </nav>
      </div>
      <SummaryCards />
      <OverviewUsageCharts />
      {!isAdmin && <LatestRequestCard />}
      {isAdmin && <AdminSiteStatisticsPanel />}

      {(showMainPanels || showUptimePanel) && (
        <div
          className={cn(
            'overview-support-grid',
            showMainPanels && showUptimePanel && 'overview-support-with-uptime'
          )}
        >
          {showMainPanels && (
            <div className='overview-support-main'>
              {isAdmin && <PerformanceHealthPanel />}
              {panels.length > 0 && (
                <div className='overview-support-panels'>{panels}</div>
              )}
            </div>
          )}
          {showUptimePanel && <UptimePanel />}
        </div>
      )}
    </div>
  )
}
