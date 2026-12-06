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
import { zodResolver } from '@hookform/resolvers/zod'
import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useMemo, useState } from 'react'
import { useForm } from 'react-hook-form'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import * as z from 'zod'

import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import {
  Form,
  FormControl,
  FormDescription,
  FormField,
  FormItem,
  FormLabel,
  FormMessage,
} from '@/components/ui/form'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { useAuthStore } from '@/stores/auth-store'

import {
  SettingsForm,
  SettingsSwitchContent,
  SettingsSwitchItem,
} from '../components/settings-form-layout'
import { SettingsPageFormActions } from '../components/settings-page-context'
import { SettingsSection } from '../components/settings-section'
import {
  getOptionValue,
  systemOptionsQueryKey,
} from '../hooks/use-system-options'
import { useUpdateOption } from '../hooks/use-update-option'
import type { SystemOptionsResponse } from '../types'

const antiRelaySchema = z.object({
  AntiRelayEnabled: z.boolean(),
  AntiRelayRejectProxyHeadersEnabled: z.boolean(),
  AntiRelayHTTPSOnlyEnabled: z.boolean(),
  AntiRelayBlockedCIDRs: z.string(),
  AntiRelayTrustedProxyCIDRs: z.string(),
})

type AntiRelayFormValues = z.infer<typeof antiRelaySchema>

type NormalizedAntiRelayValues = {
  AntiRelayEnabled: boolean
  AntiRelayRejectProxyHeadersEnabled: boolean
  AntiRelayHTTPSOnlyEnabled: boolean
  AntiRelayBlockedCIDRs: string[]
  AntiRelayTrustedProxyCIDRs: string[]
}

type AntiRelaySectionProps = {
  defaultValues: {
    AntiRelayEnabled: boolean
    AntiRelayRejectProxyHeadersEnabled: boolean
    AntiRelayHTTPSOnlyEnabled: boolean
    AntiRelayBlockedCIDRs: string[]
    AntiRelayTrustedProxyCIDRs: string[]
  }
}

type SaveRequest = {
  controller: AbortController
  readSource: string
  expectedSources: Set<string>
}

type SaveResult = {
  source: string
  state: 'idle' | 'saved' | 'error'
  values: NormalizedAntiRelayValues | null
  expectedSources: string[]
}

const splitLines = (value: string) =>
  value
    .split('\n')
    .map((entry) => entry.trim())
    .filter(Boolean)

const buildFormDefaults = (
  defaults: AntiRelaySectionProps['defaultValues']
): AntiRelayFormValues => ({
  AntiRelayEnabled: defaults.AntiRelayEnabled,
  AntiRelayRejectProxyHeadersEnabled:
    defaults.AntiRelayRejectProxyHeadersEnabled,
  AntiRelayHTTPSOnlyEnabled: defaults.AntiRelayHTTPSOnlyEnabled,
  AntiRelayBlockedCIDRs: formatCIDRs(defaults.AntiRelayBlockedCIDRs),
  AntiRelayTrustedProxyCIDRs: formatCIDRs(defaults.AntiRelayTrustedProxyCIDRs),
})

const normalizeDefaults = (
  defaults: AntiRelaySectionProps['defaultValues']
): NormalizedAntiRelayValues => ({
  AntiRelayEnabled: defaults.AntiRelayEnabled,
  AntiRelayRejectProxyHeadersEnabled:
    defaults.AntiRelayRejectProxyHeadersEnabled,
  AntiRelayHTTPSOnlyEnabled: defaults.AntiRelayHTTPSOnlyEnabled,
  AntiRelayBlockedCIDRs: defaults.AntiRelayBlockedCIDRs,
  AntiRelayTrustedProxyCIDRs: defaults.AntiRelayTrustedProxyCIDRs,
})

const normalizeFormValues = (
  values: AntiRelayFormValues
): NormalizedAntiRelayValues => ({
  AntiRelayEnabled: values.AntiRelayEnabled,
  AntiRelayRejectProxyHeadersEnabled: values.AntiRelayRejectProxyHeadersEnabled,
  AntiRelayHTTPSOnlyEnabled: values.AntiRelayHTTPSOnlyEnabled,
  AntiRelayBlockedCIDRs: splitLines(values.AntiRelayBlockedCIDRs),
  AntiRelayTrustedProxyCIDRs: splitLines(values.AntiRelayTrustedProxyCIDRs),
})

const valuesEqual = (left: unknown, right: unknown) => {
  if (Array.isArray(left) && Array.isArray(right)) {
    return JSON.stringify(left) === JSON.stringify(right)
  }
  return left === right
}

function formatCIDRs(values: string[]) {
  return values.join('\n')
}

export function AntiRelaySection(props: AntiRelaySectionProps) {
  const auth = useAuthStore((state) => state.auth)
  return (
    <AntiRelayForm
      key={`${auth.user?.id}:${auth.user?.role}:${auth.session?.sid}`}
      {...props}
    />
  )
}

function AntiRelayForm({ defaultValues }: AntiRelaySectionProps) {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const updateOption = useUpdateOption()
  const source = JSON.stringify(normalizeDefaults(defaultValues))
  const [saveResult, setSaveResult] = useState<SaveResult>({
    source,
    state: 'idle',
    values: null,
    expectedSources: [],
  })
  let currentResult = saveResult
  if (saveResult.source !== source) {
    currentResult = saveResult.expectedSources.includes(source)
      ? {
          ...saveResult,
          source,
          expectedSources: saveResult.expectedSources.filter(
            (value) => value !== source
          ),
        }
      : { source, state: 'idle', values: null, expectedSources: [] }
    setSaveResult(currentResult)
  }
  const saveState = currentResult.state
  const setSaveState = (state: SaveResult['state']) =>
    setSaveResult((current) => ({ ...current, state }))
  const baseline = currentResult.values ?? normalizeDefaults(defaultValues)
  const requestScope = useMemo(() => ({ pending: new Set<SaveRequest>() }), [])
  const [activeSave, setActiveSave] = useState<SaveRequest | null>(null)
  // A readback can reset RHF's isSubmitting before the ordered save ends.
  // Unrelated source replacements stop displaying the old request as busy.
  const isSavingSequence =
    activeSave !== null &&
    !activeSave.controller.signal.aborted &&
    activeSave.expectedSources.has(source)
  useEffect(
    () => () => {
      for (const request of requestScope.pending) request.controller.abort()
      requestScope.pending.clear()
    },
    [requestScope]
  )
  useEffect(() => {
    for (const request of requestScope.pending) {
      // Each accepted step refreshes its own source. Unrelated replacements
      // still stop the old sequence, as does unmounting on an account change.
      if (!request.expectedSources.has(source)) request.controller.abort()
    }
  }, [requestScope, source])
  const formDefaults = useMemo(
    () => buildFormDefaults(defaultValues),
    [defaultValues]
  )
  const form = useForm<AntiRelayFormValues>({
    resolver: zodResolver(antiRelaySchema),
    mode: 'onChange',
    defaultValues: formDefaults,
    values: formDefaults,
    resetOptions: { keepDirtyValues: true },
  })

  // RHF must subscribe to dirty fields to retain edits across source refreshes.
  const { isDirty, dirtyFields, isSubmitting } = form.formState

  const onSubmit = async (values: AntiRelayFormValues) => {
    if (
      [...requestScope.pending].some(
        ({ controller }) => !controller.signal.aborted
      )
    ) {
      return
    }
    const request: SaveRequest = {
      controller: new AbortController(),
      readSource: source,
      expectedSources: new Set([source]),
    }
    requestScope.pending.add(request)
    const normalized = normalizeFormValues(values)
    const changedKeys = (
      Object.keys(normalized) as Array<keyof NormalizedAntiRelayValues>
    ).filter((key) => !valuesEqual(normalized[key], baseline[key]))

    if (changedKeys.length === 0) {
      requestScope.pending.delete(request)
      toast.info(t('No changes to save'))
      return
    }

    // Keep the service reachable while an operator turns the policy on or
    // off. Configuration lists are applied before enabling the policy, while
    // disabling happens first.
    const saveOrder: Array<keyof NormalizedAntiRelayValues> = [
      'AntiRelayEnabled',
      'AntiRelayTrustedProxyCIDRs',
      'AntiRelayBlockedCIDRs',
      'AntiRelayRejectProxyHeadersEnabled',
      'AntiRelayHTTPSOnlyEnabled',
    ]
    const disabling = baseline.AntiRelayEnabled && !normalized.AntiRelayEnabled
    const orderedKeys = saveOrder.filter((key) => changedKeys.includes(key))
    if (!disabling) {
      orderedKeys.sort((left, right) => {
        if (left === 'AntiRelayEnabled') return 1
        if (right === 'AntiRelayEnabled') return -1
        return saveOrder.indexOf(left) - saveOrder.indexOf(right)
      })
    }

    setActiveSave(request)
    setSaveState('idle')
    try {
      let accepted = baseline
      const acknowledge = () => {
        const confirmed = accepted
        const sources = [request.readSource, JSON.stringify(confirmed)]
        setSaveResult((current) => ({
          ...current,
          values: confirmed,
          expectedSources: sources.filter((value) => value !== current.source),
        }))
      }
      for (const key of orderedKeys) {
        if (request.controller.signal.aborted) return
        const value = normalized[key]
        const next = { ...accepted, [key]: value }
        request.expectedSources.add(JSON.stringify(next))
        const response = await updateOption.mutateAsync({
          key,
          value: Array.isArray(value) ? JSON.stringify(value) : value,
        })
        if (request.controller.signal.aborted) return
        if (!response.success) {
          setSaveState('error')
          return
        }
        // Remember acknowledged writes even when their readback or a later
        // PUT fails. An explicit retry must only submit the remaining draft.
        accepted = next
        acknowledge()
        const refreshed = await updateOption.waitForRefresh()
        if (request.controller.signal.aborted) return
        if (!refreshed) {
          // A failed final read does not undo acknowledged writes. Finalize
          // their baseline and retain later edits; the hook reports the read.
          if (key === orderedKeys.at(-1)) break
          setSaveState('error')
          return
        }
        const latest = queryClient.getQueryData<SystemOptionsResponse>(
          systemOptionsQueryKey()
        )
        if (latest) {
          const refreshedSource = JSON.stringify(
            normalizeDefaults(getOptionValue(latest.data, defaultValues))
          )
          if (refreshedSource !== JSON.stringify(accepted)) return
          request.readSource = refreshedSource
        }
        acknowledge()
      }

      const current = form.getValues()
      form.reset(
        {
          ...values,
          AntiRelayBlockedCIDRs: formatCIDRs(normalized.AntiRelayBlockedCIDRs),
          AntiRelayTrustedProxyCIDRs: formatCIDRs(
            normalized.AntiRelayTrustedProxyCIDRs
          ),
        },
        { keepDirtyValues: false, keepDirty: false }
      )
      for (const key of Object.keys(values) as Array<
        keyof AntiRelayFormValues
      >) {
        if (current[key] !== values[key]) {
          form.setValue(key, current[key], {
            shouldDirty: true,
            shouldValidate: true,
          })
        }
      }
      setSaveState('saved')
    } catch {
      if (!request.controller.signal.aborted) setSaveState('error')
    } finally {
      requestScope.pending.delete(request)
      setActiveSave((current) => (current === request ? null : current))
    }
  }

  return (
    <SettingsSection title={t('Reverse Proxy Access Control')}>
      <Form {...form}>
        <SettingsForm onSubmit={(event) => form.handleSubmit(onSubmit)(event)}>
          <SettingsPageFormActions
            onSave={() => form.handleSubmit(onSubmit)()}
            isSaving={
              isSavingSequence || updateOption.isPending || isSubmitting
            }
            saveLabel='Save anti-relay settings'
          />

          <Alert>
            <AlertTitle>{t('Reverse-proxy access control policy')}</AlertTitle>
            <AlertDescription>
              {t(
                'This controls requests reaching the reverse-proxy entrypoint. It does not block ordinary model proxy requests by itself.'
              )}
            </AlertDescription>
          </Alert>

          {saveState === 'saved' &&
          !isDirty &&
          Object.keys(dirtyFields).length === 0 ? (
            <p className='text-success text-sm' role='status'>
              {t('Anti-relay settings saved')}
            </p>
          ) : null}
          {saveState === 'error' ? (
            <p className='text-destructive text-sm' role='alert'>
              {t('Anti-relay settings could not be saved')}
            </p>
          ) : null}

          <FormField
            control={form.control}
            name='AntiRelayEnabled'
            render={({ field }) => (
              <SettingsSwitchItem>
                <SettingsSwitchContent>
                  <FormLabel>
                    {t('Enable reverse-proxy access control')}
                  </FormLabel>
                  <FormDescription>
                    {t(
                      'Reject requests that match a blocked reverse-proxy peer IP or expose untrusted forwarding signals.'
                    )}
                  </FormDescription>
                </SettingsSwitchContent>
                <FormControl>
                  <Switch
                    checked={field.value}
                    onCheckedChange={field.onChange}
                  />
                </FormControl>
              </SettingsSwitchItem>
            )}
          />

          <FormField
            control={form.control}
            name='AntiRelayRejectProxyHeadersEnabled'
            render={({ field }) => (
              <SettingsSwitchItem>
                <SettingsSwitchContent>
                  <FormLabel>
                    {t('Reject untrusted reverse-proxy headers')}
                  </FormLabel>
                  <FormDescription>
                    {t(
                      'Reject Forwarded, Via, X-Forwarded-*, X-Real-IP and similar headers from peers outside the trusted reverse-proxy list.'
                    )}
                  </FormDescription>
                </SettingsSwitchContent>
                <FormControl>
                  <Switch
                    checked={field.value}
                    onCheckedChange={field.onChange}
                  />
                </FormControl>
              </SettingsSwitchItem>
            )}
          />

          <FormField
            control={form.control}
            name='AntiRelayHTTPSOnlyEnabled'
            render={({ field }) => (
              <SettingsSwitchItem>
                <SettingsSwitchContent>
                  <FormLabel>
                    {t('Protect reverse-proxy HTTPS/443 entry requests only')}
                  </FormLabel>
                  <FormDescription>
                    {t(
                      'When enabled, apply this policy only to requests identified as HTTPS or port 443. Turn it off to cover every request.'
                    )}
                  </FormDescription>
                </SettingsSwitchContent>
                <FormControl>
                  <Switch
                    checked={field.value}
                    onCheckedChange={field.onChange}
                  />
                </FormControl>
              </SettingsSwitchItem>
            )}
          />

          <FormField
            control={form.control}
            name='AntiRelayBlockedCIDRs'
            render={({ field }) => (
              <FormItem>
                <FormLabel>
                  {t('Blocked reverse-proxy peer IPs / CIDRs')}
                </FormLabel>
                <FormControl>
                  <Textarea
                    {...field}
                    rows={6}
                    placeholder={t(
                      'For example: 198.51.100.10 or 203.0.113.0/24'
                    )}
                  />
                </FormControl>
                <FormDescription>
                  {t(
                    'One IP or CIDR per line. These are reverse-proxy peer addresses observed by the service, not client IPs claimed by forwarding headers.'
                  )}
                </FormDescription>
                <FormMessage />
              </FormItem>
            )}
          />

          <FormField
            control={form.control}
            name='AntiRelayTrustedProxyCIDRs'
            render={({ field }) => (
              <FormItem>
                <FormLabel>{t('Trusted reverse proxies / CIDRs')}</FormLabel>
                <FormControl>
                  <Textarea
                    {...field}
                    rows={6}
                    placeholder={t('For example: 127.0.0.1 or ::1')}
                  />
                </FormControl>
                <FormDescription>
                  {t(
                    'Add the IPs or CIDRs of your Nginx, CDN, or load balancer as seen by this service. Trusted peers may send forwarding headers and take precedence over blocked peers.'
                  )}
                </FormDescription>
                <FormMessage />
              </FormItem>
            )}
          />
        </SettingsForm>
      </Form>
    </SettingsSection>
  )
}
