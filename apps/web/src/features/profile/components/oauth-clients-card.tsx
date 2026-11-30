import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useId, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Textarea } from '@/components/ui/textarea'
import { api } from '@/lib/api'
import { useAuthStore } from '@/stores/auth-store'

type OAuthClient = {
  client_id: string
  owner_user_id: number | null
  name: string
  kind: 'native' | 'web'
  redirect_uris: string[]
  enabled: boolean
}

type Registration = Pick<OAuthClient, 'name' | 'kind' | 'redirect_uris'>

export function OAuthClientsCard({ platform = false }: { platform?: boolean }) {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const user = useAuthStore((state) => state.auth.user)
  const session = useAuthStore((state) => state.auth.session?.sid)
  const formId = useId()
  const [name, setName] = useState('')
  const [kind, setKind] = useState<Registration['kind']>('web')
  const [redirects, setRedirects] = useState('')
  const [pendingDisable, setPendingDisable] = useState<string>()
  const endpoint = platform
    ? '/core/v1/admin/oauth-clients'
    : '/core/v1/oauth-clients'
  const queryKey = ['oauth-clients', user?.id, session, platform] as const
  const clients = useQuery({
    queryKey,
    enabled: Boolean(user),
    queryFn: async ({ signal }) =>
      (await api.get<OAuthClient[]>(endpoint, { signal })).data,
  })
  const create = useMutation({
    mutationFn: (input: Registration) => api.post(endpoint, input),
    onSuccess: async () => {
      setName('')
      setRedirects('')
      await queryClient.invalidateQueries({ queryKey })
    },
  })
  const disable = useMutation({
    mutationFn: (id: string) =>
      api.delete(`${endpoint}/${encodeURIComponent(id)}`),
    onSuccess: async () => {
      setPendingDisable(undefined)
      await queryClient.invalidateQueries({ queryKey })
    },
  })

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    create.mutate({
      name: name.trim(),
      kind,
      redirect_uris: redirects
        .split('\n')
        .map((line) => line.trim())
        .filter(Boolean),
    })
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          {platform ? t('Platform OAuth clients') : t('OAuth clients')}
        </CardTitle>
      </CardHeader>
      <CardContent className='space-y-4'>
        <form onSubmit={submit} className='space-y-3'>
          <div>
            <label htmlFor={`${formId}-name`}>{t('Name')}</label>
            <Input
              id={`${formId}-name`}
              value={name}
              onChange={(event) => setName(event.target.value)}
              maxLength={128}
              required
            />
          </div>
          <div>
            <label htmlFor={`${formId}-type`}>{t('Client type')}</label>
            <select
              id={`${formId}-type`}
              className='border-input bg-background min-h-11 w-full rounded-md border px-3'
              value={kind}
              onChange={(event) =>
                setKind(event.target.value === 'native' ? 'native' : 'web')
              }
            >
              <option value='web'>{t('Web')}</option>
              <option value='native'>{t('Native app')}</option>
            </select>
          </div>
          <div>
            <label htmlFor={`${formId}-redirect`}>{t('Redirect URL')}</label>
            <Textarea
              id={`${formId}-redirect`}
              value={redirects}
              onChange={(event) => setRedirects(event.target.value)}
              placeholder={
                kind === 'web'
                  ? 'https://example.org/callback'
                  : 'http://127.0.0.1/callback'
              }
              maxLength={2569}
              required
            />
          </div>
          <Button type='submit' disabled={create.isPending}>
            {t('Create')}
          </Button>
          {create.isError && <p role='alert'>{t('Failed to save')}</p>}
        </form>
        {clients.isError && (
          <div role='alert' className='flex items-center gap-3'>
            {t('Failed to load')}
            <Button variant='outline' onClick={() => void clients.refetch()}>
              {t('Retry')}
            </Button>
          </div>
        )}
        {clients.data?.length === 0 && <p>{t('No OAuth clients')}</p>}
        {clients.data?.map((client) => (
          <div key={client.client_id} className='space-y-1 border-t pt-3'>
            <div className='flex flex-wrap items-center justify-between gap-2'>
              <span className='font-medium'>{client.name}</span>
              <span>{client.enabled ? t('Enabled') : t('Disabled')}</span>
            </div>
            <code aria-label={t('Client ID')} className='break-all'>
              {client.client_id}
            </code>
            {client.redirect_uris.map((uri) => (
              <p key={uri} className='break-all'>
                {uri}
              </p>
            ))}
            {client.enabled &&
              (pendingDisable === client.client_id ? (
                <div className='flex gap-2'>
                  <Button
                    variant='destructive'
                    onClick={() => disable.mutate(client.client_id)}
                    disabled={disable.isPending}
                  >
                    {t('Disable')}
                  </Button>
                  <Button
                    variant='outline'
                    onClick={() => setPendingDisable(undefined)}
                  >
                    {t('Cancel')}
                  </Button>
                </div>
              ) : (
                <Button
                  variant='outline'
                  onClick={() => setPendingDisable(client.client_id)}
                >
                  {t('Disable')}
                </Button>
              ))}
          </div>
        ))}
        {disable.isError && <p role='alert'>{t('Failed to save')}</p>}
      </CardContent>
    </Card>
  )
}
