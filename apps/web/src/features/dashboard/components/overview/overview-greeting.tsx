/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */

import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Loader2, Pencil, RotateCcw } from 'lucide-react'
import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import {
  nativeCreditDisplay,
  walletProjection,
} from '@/features/wallet/lib/wallet-projection'
import { useWalletCurrency } from '@/hooks/use-wallet-currency'
import { normalizeInterfaceLanguage } from '@/i18n/languages'
import { api } from '@/lib/api'
import { ROLE } from '@/lib/roles'
import { useAuthStore, type AuthUser } from '@/stores/auth-store'
import { useSystemConfigStore } from '@/stores/system-config-store'

import {
  expandOverviewGreeting,
  GREETING_LANGUAGES,
  GREETING_VARIABLES,
  overviewLanguage,
  parseOverviewPreference,
  validGreetingTemplate,
  type GreetingLanguage,
  type OverviewGreetingPreference,
} from './overview-personalization-data'

import './overview-personalization.css'

const languageNames: Record<GreetingLanguage, string> = {
  en: 'English',
  zh: '简体中文',
  'zh-TW': '繁體中文',
  fr: 'Français',
  ja: '日本語',
  ru: 'Русский',
  vi: 'Tiếng Việt',
}

type GreetingProps = { preferencesEnabled: boolean }

export function OverviewGreeting({ preferencesEnabled }: GreetingProps) {
  const user = useAuthStore((state) => state.auth.user)
  return user ? (
    <OverviewGreetingSession
      key={user.id}
      user={user}
      preferencesEnabled={preferencesEnabled}
    />
  ) : null
}
function OverviewGreetingSession({
  user,
  preferencesEnabled,
}: GreetingProps & { user: AuthUser }) {
  const { t, i18n } = useTranslation()
  const client = useQueryClient()
  const wallet = useWalletCurrency()
  const site = useSystemConfigStore((state) => state.config.systemName)
  const [clock, setClock] = useState(() => new Date())
  const [editor, setEditor] = useState<{
    language: GreetingLanguage
    template: string
    revision: number
  } | null>(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState(false)
  useEffect(() => {
    const timer = setInterval(() => setClock(new Date()), 30_000)
    return () => clearInterval(timer)
  }, [])
  const preference = useQuery({
    queryKey: ['overview-greeting', user.id],
    enabled: preferencesEnabled,
    queryFn: async ({ signal }) => {
      const { data, status } = await api.get<{
        success: boolean
        data: unknown
      }>('/api/assistant/workspace/greeting', {
        signal,
        // Older backends do not expose this optional preference API.
        validateStatus: (status) =>
          (status >= 200 && status < 300) || status === 404,
        skipBusinessError: true,
      })
      if (status === 404) return null
      if (data.success !== true) throw new Error('Greeting unavailable')
      return parseOverviewPreference(data.data)
    },
    retry: false,
    staleTime: 30_000,
  })
  // Disabled queries can still contain an earlier preference from the cache.
  const customization = preferencesEnabled ? preference.data : null
  // Discard the draft before rendering if the server no longer offers the editor.
  if (customization === null && editor !== null) setEditor(null)
  const language = overviewLanguage(i18n.resolvedLanguage || i18n.language)
  const level =
    user.role >= ROLE.SUPER_ADMIN
      ? t('Super administrator')
      : user.role >= ROLE.ADMIN
        ? t('Administrator')
        : t('User')
  const valuesFor = (locale: string) => ({
    $name: user.display_name || user.username,
    $time: new Intl.DateTimeFormat(locale, {
      hour: '2-digit',
      minute: '2-digit',
    }).format(clock),
    $date: new Intl.DateTimeFormat(locale, { dateStyle: 'medium' }).format(
      clock
    ),
    $weekday: new Intl.DateTimeFormat(locale, { weekday: 'long' }).format(
      clock
    ),
    $level: level,
    $site: site,
    $balance: walletProjection(user).native
      ? nativeCreditDisplay(
          walletProjection(user).available,
          t('Credits'),
          t('Unknown')
        )
      : wallet.formatQuota(
          user.financial_projection_available === false ? 0 : (user.quota ?? 0)
        ),
  })
  const defaultTemplate = (locale: string) =>
    t('Hi, $name. It’s $time.', { lng: normalizeInterfaceLanguage(locale) })
  const template =
    customization?.templates[language] || defaultTemplate(language)
  const greeting = expandOverviewGreeting(template, valuesFor(language))
  const startEditing = () => {
    if (!customization) return
    setError(false)
    setEditor({
      language,
      template: customization.templates[language] ?? '',
      revision: customization.revision,
    })
  }

  async function save() {
    if (
      !editor ||
      saving ||
      !customization ||
      preference.isError ||
      !validGreetingTemplate(editor.template) ||
      useAuthStore.getState().auth.user?.id !== user.id
    ) {
      return
    }
    setSaving(true)
    setError(false)
    try {
      const { data } = await api.put<{ success: boolean; data: unknown }>(
        '/api/assistant/workspace/greeting',
        editor
      )
      if (!data.success) throw new Error('Greeting not saved')
      const saved: OverviewGreetingPreference = parseOverviewPreference(
        data.data
      )
      if (useAuthStore.getState().auth.user?.id !== user.id) return
      client.setQueryData(['overview-greeting', user.id], saved)
      setEditor(null)
    } catch {
      setError(true)
      void preference.refetch()
    } finally {
      setSaving(false)
    }
  }

  return (
    <>
      <section
        className='overview-greeting'
        aria-label={t('Overview greeting')}
      >
        <div className='overview-greeting-meta'>
          <span>
            {valuesFor(language).$date} · {valuesFor(language).$weekday}
          </span>
          {preferencesEnabled && (
            <Button
              type='button'
              size='icon'
              variant='ghost'
              className='size-11'
              disabled={!customization || preference.isError}
              onClick={startEditing}
              aria-label={t('Edit overview greeting')}
            >
              <Pencil className='size-4' />
            </Button>
          )}
        </div>
        <div className='overview-greeting-quote'>
          <h2 className='overview-greeting-message'>{greeting}</h2>
        </div>
        {preferencesEnabled && preference.isError && (
          <p role='alert' className='text-muted-foreground mt-3 text-xs'>
            {t(
              'Saved greeting could not be loaded. The default greeting is shown.'
            )}{' '}
            <Button
              type='button'
              size='sm'
              variant='link'
              onClick={() => void preference.refetch()}
            >
              {t('Retry')}
            </Button>
          </p>
        )}
      </section>
      <Dialog
        open={Boolean(editor)}
        onOpenChange={(open) => {
          if (!open && !saving) setEditor(null)
        }}
      >
        <DialogContent className='sm:max-w-2xl'>
          <DialogHeader>
            <DialogTitle>{t('Edit overview greeting')}</DialogTitle>
            <DialogDescription>
              {t(
                'Each language has its own greeting. Leave blank to use the default.'
              )}
            </DialogDescription>
          </DialogHeader>
          {editor && (
            <div className='space-y-4'>
              <label className='block space-y-2 text-sm'>
                <span>{t('Language')}</span>
                <select
                  className='border-input bg-background h-10 w-full rounded-lg border px-3'
                  disabled={saving}
                  value={editor.language}
                  onChange={(event) => {
                    const selected = event.target.value as GreetingLanguage
                    setEditor({
                      ...editor,
                      language: selected,
                      template: customization?.templates[selected] ?? '',
                    })
                  }}
                >
                  {GREETING_LANGUAGES.map((locale) => (
                    <option key={locale} value={locale}>
                      {languageNames[locale]}
                    </option>
                  ))}
                </select>
              </label>
              <label className='block space-y-2 text-sm'>
                <span>{t('Greeting template')}</span>
                <textarea
                  className='border-input bg-background min-h-28 w-full resize-y rounded-xl border p-3'
                  disabled={saving}
                  value={editor.template}
                  placeholder={defaultTemplate(editor.language)}
                  onChange={(event) =>
                    setEditor({ ...editor, template: event.target.value })
                  }
                />
              </label>
              <div className='flex flex-wrap gap-2'>
                {GREETING_VARIABLES.map((variable) => (
                  <Button
                    type='button'
                    key={variable}
                    variant='outline'
                    size='sm'
                    disabled={saving}
                    onClick={() =>
                      setEditor({
                        ...editor,
                        template: editor.template + variable,
                      })
                    }
                  >
                    <code>{variable}</code>
                  </Button>
                ))}
              </div>
              <p className='text-muted-foreground text-xs'>
                {t('Use $$ for a dollar sign. Up to 512 characters.')}
              </p>
              <blockquote className='bg-muted/40 rounded-xl p-5 text-xl leading-relaxed break-words whitespace-pre-wrap'>
                “
                {expandOverviewGreeting(
                  editor.template || defaultTemplate(editor.language),
                  valuesFor(editor.language)
                )}
                ”
              </blockquote>
              {!validGreetingTemplate(editor.template) && (
                <p role='alert' className='text-destructive text-sm'>
                  {t(
                    'Use only the listed variables and at most 512 characters.'
                  )}
                </p>
              )}
              {error && (
                <div
                  role='alert'
                  className='text-destructive space-y-2 text-sm'
                >
                  <p>
                    {t(
                      'The greeting was not saved. It may have changed elsewhere. Reload the saved version before editing again.'
                    )}
                  </p>
                  <Button
                    type='button'
                    size='sm'
                    variant='outline'
                    disabled={!customization || preference.isFetching}
                    onClick={() => {
                      setEditor({
                        language: editor.language,
                        template:
                          customization?.templates[editor.language] ?? '',
                        revision: customization?.revision ?? editor.revision,
                      })
                      setError(false)
                    }}
                  >
                    {t('Reload saved version')}
                  </Button>
                </div>
              )}
              <div className='flex flex-wrap justify-between gap-3 border-t pt-4'>
                <Button
                  type='button'
                  variant='ghost'
                  disabled={saving}
                  onClick={() => setEditor({ ...editor, template: '' })}
                >
                  <RotateCcw className='size-4' />
                  {t('Use the default greeting')}
                </Button>
                <Button
                  type='button'
                  disabled={
                    saving ||
                    error ||
                    !customization ||
                    preference.isError ||
                    !validGreetingTemplate(editor.template)
                  }
                  onClick={() => void save()}
                >
                  {saving && <Loader2 className='size-4 animate-spin' />}
                  {t('Save')}
                </Button>
              </div>
            </div>
          )}
        </DialogContent>
      </Dialog>
    </>
  )
}
