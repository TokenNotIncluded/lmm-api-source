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
import {
  Activity,
  Box,
  Building2,
  Cable,
  CreditCard,
  FileText,
  Globe2,
  Key,
  LayoutDashboard,
  LifeBuoy,
  Medal,
  MessageSquare,
  PhoneCall,
  Radio,
  Rss,
  Server,
  ServerCog,
  ShieldCheck,
  Settings,
  Terminal,
  User,
  Users,
  Wallet,
} from 'lucide-react'
import { useTranslation } from 'react-i18next'

import { StoreIcon } from '@/components/layout/components/store-icon'
import type { SidebarData } from '@/components/layout/types'
import { useHeroSmsNavigation } from '@/features/email-activations/purchase-capabilities'
import type { PluginInfo } from '@/features/plugins/api'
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
import { hasPermission } from '@/lib/admin-permissions'
import { isConsoleActivated } from '@/lib/console-activation'
import { ROLE } from '@/lib/roles'
import { useAuthStore } from '@/stores/auth-store'

/**
 * Root navigation groups for the application sidebar.
 *
 * These are shown when the URL does not match any nested sidebar view
 * registered in `layout/lib/sidebar-view-registry.ts`.
 */
export function useSidebarData(plugins?: PluginInfo[]): SidebarData {
  const { t } = useTranslation()
  const user = useAuthStore((state) => state.auth.user)
  const consoleActivated = isConsoleActivated(user)
  const showHeroSms = useHeroSmsNavigation(
    Boolean(user) && consoleActivated,
    plugins
  )

  return {
    navGroups: [
      {
        id: 'general',
        title: t('Data Analysis'),
        items: [
          { title: t('Overview'), url: '/dashboard/overview', icon: Activity },
          {
            title: t('Dashboard'),
            url: '/dashboard/models',
            icon: LayoutDashboard,
          },
          { title: t('Usage Logs'), url: '/usage-logs/common', icon: FileText },
          { title: t('Rankings'), url: '/rankings', icon: Medal },
        ],
      },
      {
        id: 'developer',
        title: t('Developers'),
        items: [
          {
            title: t('Models and pricing'),
            url: '/pricing',
            icon: Box,
            interaction: 'model-panel',
          },
          { title: t('Integration guide'), url: '/developers', icon: FileText },
          { title: t('API Keys'), url: '/keys', icon: Key },
          {
            title: t('OAuth client sessions'),
            url: '/oauth-sessions',
            icon: ShieldCheck,
          },
          { title: t('SSMCP'), url: '/ssmcp', icon: Cable },
          { title: t('Status detection'), url: '/status', icon: Server },
        ],
      },
      {
        id: 'forge',
        title: t('Ecosystem'),
        items: [
          { title: t('Shop'), url: '/store', icon: StoreIcon },
          { title: t('AI directory'), url: '/ai-directory', icon: Globe2 },
          { title: t('Forum'), url: '/forum', icon: MessageSquare },
          { title: 'DevRel', url: '/devrel', icon: Users },
          { title: 'RSS', url: '/rss', icon: Rss },
          { title: t('Scripts'), url: '/scripts', icon: FileText },
        ],
      },
      {
        id: 'personal',
        title: t('Account'),
        items: [
          { title: t('Wallet'), url: '/wallet', icon: Wallet },
          { title: t('Company'), url: '/company', icon: Building2 },
          { title: t('Profile'), url: '/profile', icon: User },
          { title: t('Submit a ticket'), url: '/support', icon: LifeBuoy },
        ],
      },
      ...(showHeroSms
        ? [
            {
              id: 'services',
              title: t('Other services'),
              items: [
                {
                  title: t('Temporary activations'),
                  url: '/temporary-activations' as const,
                  icon: PhoneCall,
                },
              ],
            },
          ]
        : []),
      {
        id: 'admin',
        title: t('Admin'),
        items: [
          ...(user &&
          user.role >= ROLE.ADMIN &&
          hasPermission(user, 'acquisition', 'read')
            ? [
                {
                  title: t('Operations analytics'),
                  icon: Users,
                  items: [
                    {
                      title: t('User acquisition'),
                      url: '/operations/sources',
                    },
                  ],
                },
              ]
            : []),
          {
            title: t('Channels'),
            url: '/channels',
            icon: Radio,
          },
          {
            title: t('Management terminal'),
            url: '/operations/terminal',
            icon: Terminal,
            requiredRole: ROLE.ADMIN,
          },
          {
            title: t('Version updates'),
            url: '/operations/releases',
            icon: FileText,
            requiredRole: ROLE.ADMIN,
          },
          {
            title: t('Pricing management'),
            url: '/admin/pricing',
            icon: CreditCard,
            requiredRole: ROLE.SUPER_ADMIN,
          },
          {
            title: t('Core Settings'),
            url: '/system-settings',
            icon: Settings,
            requiredRole: ROLE.ADMIN,
          },
          {
            title: t('Plugin management'),
            url: '/extensions/plugins',
            icon: Box,
            requiredRole: ROLE.ADMIN,
          },
          {
            title: t('Models'),
            url: '/models/metadata',
            icon: Box,
          },
          {
            title: t('Users'),
            url: '/users',
            icon: Users,
          },
          {
            title: t('System Info'),
            url: '/system-info',
            icon: ServerCog,
            requiredRole: ROLE.SUPER_ADMIN,
          },
        ],
      },
    ],
  }
}
