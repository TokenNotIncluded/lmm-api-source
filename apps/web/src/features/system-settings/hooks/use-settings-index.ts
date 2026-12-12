/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'

import { useCapabilityFreshness } from '@/hooks/use-capability-freshness'
import { ROLE } from '@/lib/roles'
import { useAuthStore } from '@/stores/auth-store'

import { buildSettingsSearchIndex } from '../utils/settings-search-index'
import { useSystemOptions } from './use-system-options'

export function useSettingsIndex() {
  const { t } = useTranslation()
  const role = useAuthStore((state) => state.auth.user?.role ?? ROLE.GUEST)
  const options = useSystemOptions(role === ROLE.SUPER_ADMIN, false, 'session')
  const phase = useCapabilityFreshness(options)
  const available =
    role === ROLE.SUPER_ADMIN && phase === 'fresh' ? options.data : undefined
  return useMemo(
    () => buildSettingsSearchIndex(t, role, 'core', available),
    [t, role, available]
  )
}
