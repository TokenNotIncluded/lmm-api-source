/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { z } from 'zod'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { api } from '@/lib/api'
import { useAuthStore } from '@/stores/auth-store'

const handlePath = '/api/user/self/handle'
const handleResponse = z.object({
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

export function AccountHandleEditor({
  onProfileUpdate,
}: {
  onProfileUpdate: () => void | Promise<void>
}) {
  const { t, i18n } = useTranslation()
  const { handle, key, scope } = useAccountHandle()
  const queryClient = useQueryClient()
  const [draft, setDraft] = useState<string>()
  const profile = handle.data
  const change = useMutation({
    mutationFn: async (value: string) => {
      const response = await api.put(
        handlePath,
        { handle: value },
        { authScope: scope, skipErrorHandler: true }
      )
      return handleResponse.parse(response.data).data
    },
    onSuccess: (profile) => {
      const { auth } = useAuthStore.getState()
      if (
        auth.user?.id !== scope.userId ||
        auth.session?.sid !== scope.sessionId
      )
        return
      if (auth.user) auth.setUser({ ...auth.user, username: profile.handle })
      queryClient.setQueryData(key, profile)
      setDraft(undefined)
      void onProfileUpdate()
    },
  })
  if (!profile) return null

  const value = draft ?? (profile.needs_setup ? '' : profile.handle)
  const date = profile.next_change_at
    ? new Date(profile.next_change_at)
    : undefined
  const locked = !!date && date.getTime() > Date.now()

  function submit(event: FormEvent) {
    event.preventDefault()
    if (!locked && !change.isPending) change.mutate(value.toLowerCase())
  }

  return (
    <form onSubmit={submit} className='mt-6 space-y-3 border-t pt-5'>
      <Label htmlFor='profile-username'>
        {profile.needs_setup ? t('Choose a username') : t('Username')}
      </Label>
      <Input
        id='profile-username'
        value={value}
        onChange={(event) => {
          change.reset()
          setDraft(event.target.value)
        }}
        maxLength={20}
        pattern='[A-Za-z][A-Za-z0-9_\\-]{1,18}[A-Za-z0-9]'
        autoComplete='username'
        required
        disabled={locked || change.isPending}
        aria-describedby='profile-handle-help'
        className='min-h-11'
      />
      <p id='profile-handle-help' className='text-muted-foreground text-xs'>
        {locked && date
          ? t('You can change your handle again on {{date}}.', {
              date: new Intl.DateTimeFormat(i18n.language, {
                dateStyle: 'long',
              }).format(date),
            })
          : t('Your handle can be changed once a month.')}
      </p>
      {change.isError && <p role='alert'>{t('Save failed, please retry')}</p>}
      {change.isSuccess && (
        <p role='status'>{t('Profile updated successfully')}</p>
      )}
      <Button
        type='submit'
        disabled={
          locked ||
          change.isPending ||
          (!profile.needs_setup && value.toLowerCase() === profile.handle)
        }
      >
        {change.isPending ? t('Saving...') : t('Save changes')}
      </Button>
    </form>
  )
}
