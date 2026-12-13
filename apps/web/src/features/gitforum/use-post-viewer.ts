/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery } from '@tanstack/react-query'
import { isAxiosError } from 'axios'

import { useAuthStore } from '@/stores/auth-store'

import { loadForumContext } from './api'

export function viewerKey(
  userId: number | undefined,
  sessionId: string | undefined,
  post: string
) {
  return ['gitforum', 'viewer', userId, sessionId, post] as const
}

// Share one live read for the like, moderation controls and status. A missing
// post takes precedence over older Markdown still available on Pages.
export function usePostViewer(post: string) {
  const userId = useAuthStore((state) => state.auth.user?.id)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  return useQuery({
    queryKey: viewerKey(userId, sessionId, post),
    queryFn: async ({ signal }) => {
      if (!userId || !sessionId) throw new Error('Missing forum session')
      try {
        const context = await loadForumContext(
          { userId, sessionId },
          signal,
          post
        )
        if (typeof context.liked !== 'boolean') {
          throw new Error('Missing like state')
        }
        return context
      } catch (error) {
        if (
          isAxiosError(error) &&
          error.response?.status === 404 &&
          error.response.data?.error?.code === 'POST_NOT_FOUND'
        ) {
          return null
        }
        throw error
      }
    },
    enabled: !!userId && !!sessionId,
    retry: false,
    staleTime: 60_000,
    gcTime: 30 * 60_000,
  })
}
