/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { z } from 'zod'

import { api } from '@/lib/api'
import { useAuthStore } from '@/stores/auth-store'

export const handlePath = '/api/user/self/handle'
export const handleResponse = z.object({
  success: z.literal(true),
  data: z.object({
    handle: z.string(),
    needs_setup: z.boolean(),
    next_change_at: z.string().nullable(),
  }),
})

export function useAccountHandle() {
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  const scope = { userId, sessionId }
  const key = ['account-handle', userId, sessionId] as const
  const handle = useQuery({
    queryKey: key,
    queryFn: async ({ signal }) => {
      const response = await api.get(handlePath, {
        signal,
        authScope: scope,
        skipErrorHandler: true,
        validateStatus: (status) => status === 200 || status === 404,
      })
      return response.status === 404
        ? null
        : handleResponse.parse(response.data).data
    },
    enabled: !!userId && !!sessionId,
    retry: false,
  })
  return { handle, key, scope }
}
