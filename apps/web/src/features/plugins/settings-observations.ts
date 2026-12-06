/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { isAxiosError } from 'axios'
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useState,
} from 'react'

import { getServerErrorMessage } from '@/lib/server-error-message'

export const features = {
  toolmarket: ['toolReview'],
  store: ['storeReview', 'merchantConfig'],
  operations: ['scripts'],
  checkins: ['rewards'],
  acquisition: ['links'],
  assistant: ['assistantRoute'],
  'hero-sms': ['activations'],
} as const
export type Feature = (typeof features)[keyof typeof features][number]
export type Result =
  | 'missingApi'
  | 'readFailed'
  | 'noFunding'
  | 'noRoute'
  | 'needsSetup'
  | 'off'
  | 'configured'
  | 'available'
  | 'funded'
  | 'noPurchases'
type Observation = { result: Result; checkedAt: number; writable?: boolean }
export type Observations = Partial<Record<Feature, Observation>>
type Report = (feature: Feature, observation: Observation) => void
export const PluginObservationContext = createContext<Report | null>(null)

// Owned by the currently mounted administrator session. No request or secret
// is stored here; each panel reports only facts from its existing read.
export function usePluginObservations() {
  const [observations, setObservations] = useState<Observations>({})
  const report = useCallback<Report>((feature, observation) => {
    setObservations((current) => {
      const old = current[feature]
      if (old && old.checkedAt > observation.checkedAt) {
        return current
      }
      if (
        old?.checkedAt === observation.checkedAt &&
        old.result === observation.result &&
        old.writable === observation.writable
      ) {
        return current
      }
      return { ...current, [feature]: observation }
    })
  }, [])
  return { observations, report }
}

export function useReportPluginSetting(
  feature: Feature,
  result: Result | undefined,
  checkedAt: number,
  writable?: boolean
) {
  const report = useContext(PluginObservationContext)
  useEffect(() => {
    if (report && result && checkedAt > 0) {
      report(feature, { result, checkedAt, writable })
    }
  }, [report, feature, result, checkedAt, writable])
}

export function pluginReadTime(query: {
  isFetchedAfterMount: boolean
  dataUpdatedAt: number
  errorUpdatedAt: number
}) {
  return query.isFetchedAfterMount
    ? Math.max(query.dataUpdatedAt, query.errorUpdatedAt)
    : 0
}

export function settingsReadFailure(
  error: unknown
): 'missingApi' | 'readFailed' {
  const reason = getServerErrorMessage(error)?.trim().toLowerCase()
  return (isAxiosError(error) && error.response?.status === 404) ||
    reason === 'api endpoint not found'
    ? 'missingApi'
    : 'readFailed'
}
