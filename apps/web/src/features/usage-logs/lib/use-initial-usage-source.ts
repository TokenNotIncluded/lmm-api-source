/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { useEffect } from 'react'

import { useUsageLogsContext } from '../components/usage-logs-provider'
import type { FetchLogsConfig } from '../types'
import type { LogsPage } from './history-response'
import { fetchLogsByCategory } from './utils'

/** Select imported history once when the initial native result has no matches. */
export function useInitialUsageSource(
  nativeLogs: LogsPage | undefined,
  nativeReady: boolean,
  config: FetchLogsConfig
) {
  const {
    initialUsageSourcePending,
    resolveInitialUsageSource,
    archive,
    setArchive,
  } = useUsageLogsContext()
  const ready =
    !config.historical &&
    config.logCategory === 'common' &&
    nativeReady &&
    nativeLogs?.kind === 'common'

  const unmapped =
    ready && !config.isAdmin && nativeLogs.history_unmapped === true
  const eligible = ready && initialUsageSourcePending
  const checkMatches = eligible && nativeLogs.total === 0
  const needsRange =
    archive?.isAdmin !== config.isAdmin || archive?.unmapped === true
  const history = useQuery({
    queryKey: [
      'usage-initial-history',
      config.scope?.userId,
      config.scope?.sessionId,
      config.scope?.role,
      config.isAdmin,
      checkMatches ? config.searchParams : null,
      checkMatches ? config.columnFilters : null,
    ],
    queryFn: async ({ signal }) => {
      const result = await fetchLogsByCategory({
        ...config,
        // The server reports the scope's complete range before applying filters.
        // For the archive shortcut alone, avoid aggregating an unbounded interval.
        searchParams: checkMatches
          ? config.searchParams
          : { startTime: 0, endTime: 0 },
        columnFilters: checkMatches ? config.columnFilters : [],
        historical: true,
        page: 1,
        pageSize: 1,
        signal,
      })
      return result.data?.kind === 'historical'
        ? { matches: result.data.total > 0, range: result.data.imported_range }
        : null
    },
    enabled:
      ready && !unmapped && (checkMatches || needsRange) && !!config.scope,
    staleTime: 300_000,
    retry: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
  })

  useEffect(() => {
    // No identity mapping is different from a verified empty archive.
    // Ignore cached probe results for this session until the mapping exists.
    if (unmapped) {
      if (!archive?.unmapped || archive.isAdmin) {
        setArchive({ isAdmin: false, unmapped: true })
      }
      if (eligible) resolveInitialUsageSource(false)
      return
    }
    if (
      ready &&
      needsRange &&
      (history.isError || history.isSuccess) &&
      !history.isFetching
    ) {
      setArchive({ isAdmin: config.isAdmin, range: history.data?.range })
    }
    if (!eligible) return
    if (nativeLogs.total > 0 || history.isError) {
      resolveInitialUsageSource(false)
    } else if (history.isSuccess && !history.isFetching) {
      resolveInitialUsageSource(history.data?.matches ?? false)
    }
  }, [
    ready,
    unmapped,
    archive?.unmapped,
    archive?.isAdmin,
    needsRange,
    setArchive,
    config.isAdmin,
    eligible,
    nativeLogs?.total,
    history.isError,
    history.isSuccess,
    history.isFetching,
    history.data,
    resolveInitialUsageSource,
  ])
}
