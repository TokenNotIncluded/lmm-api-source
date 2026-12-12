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
/* eslint-disable react-refresh/only-export-components */
import {
  createContext,
  useCallback,
  useContext,
  useState,
  type ReactNode,
} from 'react'

import { useIsAdmin } from '@/hooks/use-admin'

import type { ChannelAffinityInfo } from '../types'

export type LogsViewScope = 'all' | 'self'
export type UsageSource = 'native' | 'historical'

interface ArchiveScope {
  unmapped?: boolean
  isAdmin: boolean
  range?: [number, number] | null
}

interface UsageLogsContextValue {
  selectedUserId: number | null
  setSelectedUserId: (userId: number | null) => void
  userInfoDialogOpen: boolean
  setUserInfoDialogOpen: (open: boolean) => void
  affinityTarget: ChannelAffinityInfo | null
  setAffinityTarget: (target: ChannelAffinityInfo | null) => void
  affinityDialogOpen: boolean
  setAffinityDialogOpen: (open: boolean) => void
  sensitiveVisible: boolean
  setSensitiveVisible: (visible: boolean) => void
  usageSource: UsageSource
  setUsageSource: (source: UsageSource) => void
  initialUsageSourcePending: boolean
  resolveInitialUsageSource: (hasHistoricalLogs: boolean) => void
  archive: ArchiveScope | undefined
  setArchive: (archive: ArchiveScope) => void
  viewScope: LogsViewScope
  setViewScope: (scope: LogsViewScope) => void
}

const UsageLogsContext = createContext<UsageLogsContextValue | undefined>(
  undefined
)

export function UsageLogsProvider({
  children,
  source,
  scope,
}: {
  children: ReactNode
  source?: UsageSource
  scope?: LogsViewScope
}) {
  const [selectedUserId, setSelectedUserId] = useState<number | null>(null)
  const [userInfoDialogOpen, setUserInfoDialogOpen] = useState(false)
  const [affinityTarget, setAffinityTarget] =
    useState<ChannelAffinityInfo | null>(null)
  const [affinityDialogOpen, setAffinityDialogOpen] = useState(false)
  const [sensitiveVisible, setSensitiveVisible] = useState(true)
  const [viewScope, setViewScope] = useState<LogsViewScope>('all')
  const [archive, setArchive] = useState<ArchiveScope>()
  const [sourceSelection, setSourceSelection] = useState({
    source: 'native' as UsageSource,
    pending: true,
  })
  const setUsageSource = useCallback((source: UsageSource) => {
    setSourceSelection({ source, pending: false })
  }, [])
  const resolveInitialUsageSource = useCallback(
    (hasHistoricalLogs: boolean) => {
      setSourceSelection((current) =>
        current.pending
          ? {
              source: hasHistoricalLogs ? 'historical' : 'native',
              pending: false,
            }
          : current
      )
    },
    []
  )

  return (
    <UsageLogsContext.Provider
      value={{
        selectedUserId,
        setSelectedUserId,
        userInfoDialogOpen,
        setUserInfoDialogOpen,
        affinityTarget,
        setAffinityTarget,
        affinityDialogOpen,
        setAffinityDialogOpen,
        sensitiveVisible,
        setSensitiveVisible,
        viewScope: scope ?? viewScope,
        setViewScope,
        usageSource: source ?? sourceSelection.source,
        setUsageSource,
        initialUsageSourcePending:
          source === undefined && sourceSelection.pending,
        resolveInitialUsageSource,
        archive,
        setArchive,
      }}
    >
      {children}
    </UsageLogsContext.Provider>
  )
}

export function useUsageLogsContext() {
  const context = useContext(UsageLogsContext)
  if (!context) {
    throw new Error('useUsageLogsContext must be used within UsageLogsProvider')
  }
  return context
}

/**
 * Resolves the effective admin scope for usage logs: whether the current
 * user is allowed to view all users' logs (`canManageScope`), and whether
 * their current view preference (`viewScope`) has that scope active
 * (`isAdminView`). Data fetching and admin-only UI should key off
 * `isAdminView` rather than raw role, so an admin who switches to "only
 * mine" is treated exactly like a regular user for that view.
 */
export function useLogsViewScope() {
  const canManageScope = useIsAdmin()
  const { viewScope, setViewScope, usageSource, setUsageSource } =
    useUsageLogsContext()

  return {
    canManageScope,
    viewScope,
    setViewScope,
    usageSource,
    setUsageSource,
    // Source selection is independent of whether the viewer reads all or self.
    historical: usageSource === 'historical',
    isAdminView: canManageScope && viewScope === 'all',
  }
}
