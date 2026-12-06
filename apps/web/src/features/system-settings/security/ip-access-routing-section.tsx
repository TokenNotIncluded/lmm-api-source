/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.
*/

import { zodResolver } from '@hookform/resolvers/zod'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useMemo, useRef } from 'react'
import { useForm, useWatch } from 'react-hook-form'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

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
import { api } from '@/lib/http-client'

import { updateSystemOption, validateSystemOptions } from '../api'
import { SettingsForm } from '../components/settings-form-layout'
import { SettingsPageFormActions } from '../components/settings-page-context'
import { SettingsSection } from '../components/settings-section'
import {
  createIPAccessRoutingSchema,
  DEFAULT_IP_ACCESS_ROUTING_RULES,
  type IPAccessRoutingFormValues,
  hasChinaSsmcpEdition,
  setChinaSsmcpEdition,
  normalizeIPAccessRoutingRules,
} from './ip-access-routing-config'
import { RegionRuleBuilder } from './region-rule-builder'

type Props = {
  defaultValues: {
    IPAccessRoutingRules: string
  }
}

export function IPAccessRoutingSection({ defaultValues }: Props) {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const schema = useMemo(() => createIPAccessRoutingSchema(t), [t])
  const initialRules = normalizeIPAccessRoutingRules(
    defaultValues.IPAccessRoutingRules
  )
  const baselineRef = useRef(initialRules)
  const form = useForm<IPAccessRoutingFormValues>({
    resolver: zodResolver(schema),
    mode: 'onChange',
    defaultValues: { IPAccessRoutingRules: initialRules },
  })
  const rules = useWatch({
    control: form.control,
    name: 'IPAccessRoutingRules',
  })
  const editionEnabled = hasChinaSsmcpEdition(rules)
  const edition = useQuery({
    queryKey: ['site-edition'],
    queryFn: async () => {
      const response = await api.get<{ data: { ssmcp_available: boolean } }>(
        '/api/site/edition',
        { skipErrorHandler: true, skipAuthRefresh: true }
      )
      return response.data.data.ssmcp_available
    },
    retry: false,
  })
  const saveRules = useMutation({
    mutationFn: async (rules: string) => {
      const validation = await validateSystemOptions({
        IPAccessRoutingRules: rules,
      })
      if (!validation.success) {
        throw new Error(validation.message || t('Routing rules are invalid.'))
      }

      const response = await updateSystemOption({
        key: 'IPAccessRoutingRules',
        value: rules,
      })
      if (!response.success) {
        throw new Error(response.message || t('Failed to update setting'))
      }
    },
  })

  useEffect(() => {
    baselineRef.current = initialRules
    form.reset({ IPAccessRoutingRules: initialRules })
  }, [form, initialRules])

  const onSubmit = async (values: IPAccessRoutingFormValues) => {
    const rules = normalizeIPAccessRoutingRules(values.IPAccessRoutingRules)
    if (rules === baselineRef.current) {
      toast.info(t('No changes to save'))
      return
    }

    form.clearErrors('IPAccessRoutingRules')
    try {
      await saveRules.mutateAsync(rules)
      baselineRef.current = rules
      form.reset({ IPAccessRoutingRules: rules })
      await queryClient.invalidateQueries({ queryKey: ['system-options'] })
      toast.success(t('Setting updated successfully'))
    } catch (error) {
      const message =
        error instanceof Error ? error.message : t('Failed to update setting')
      form.setError('IPAccessRoutingRules', { type: 'server', message })
      toast.error(message)
    }
  }

  return (
    <SettingsSection title={t('IP & Region Routing')}>
      <Form {...form}>
        <SettingsForm onSubmit={(event) => form.handleSubmit(onSubmit)(event)}>
          <SettingsPageFormActions
            onSave={() => form.handleSubmit(onSubmit)()}
            isSaving={saveRules.isPending}
            saveLabel='Save changes'
          />

          <div className='flex items-start justify-between gap-4'>
            <div className='space-y-1'>
              <label
                htmlFor='china-ssmcp-edition'
                className='text-sm font-medium'
              >
                {t('SSMCP edition for mainland China')}
              </label>
              <p
                id='china-ssmcp-description'
                className='text-muted-foreground text-sm'
              >
                {t(
                  'Show the SSMCP relay site to visitors in mainland China. Other visitors see the full site.'
                )}
              </p>
              {edition.data !== true && !edition.isPending && (
                <p className='text-muted-foreground text-sm'>
                  {t('The SSMCP edition is unavailable on this server.')}
                </p>
              )}
            </div>
            <Switch
              id='china-ssmcp-edition'
              aria-describedby='china-ssmcp-description'
              checked={editionEnabled}
              disabled={
                saveRules.isPending ||
                (!editionEnabled && edition.data !== true)
              }
              onCheckedChange={(checked) =>
                form.setValue(
                  'IPAccessRoutingRules',
                  setChinaSsmcpEdition(rules, checked),
                  {
                    shouldDirty: true,
                    shouldValidate: true,
                  }
                )
              }
            />
          </div>

          <Alert>
            <AlertTitle>{t('First matching rule wins')}</AlertTitle>
            <AlertDescription>
              {t(
                'Rules run from top to bottom; direct allows and reject blocks. Add fallback: direct or fallback: reject to set the default for unmatched requests; without it, unmatched requests use direct.'
              )}
            </AlertDescription>
          </Alert>

          <Alert variant='destructive'>
            <AlertTitle>{t('Keep management access first')}</AlertTitle>
            <AlertDescription>
              {t(
                'Put direct rules for trusted management IPs above broad reject rules so you do not lock yourself out.'
              )}
            </AlertDescription>
          </Alert>

          <RegionRuleBuilder
            onApply={(rules) =>
              form.setValue('IPAccessRoutingRules', rules, {
                shouldDirty: true,
                shouldValidate: true,
              })
            }
          />

          <FormField
            control={form.control}
            name='IPAccessRoutingRules'
            render={({ field }) => (
              <FormItem>
                <FormLabel>{t('Routing rules')}</FormLabel>
                <FormControl>
                  <Textarea
                    {...field}
                    className='min-h-72 resize-y font-mono text-sm leading-6'
                    rows={14}
                    autoCapitalize='none'
                    autoCorrect='off'
                    spellCheck={false}
                    placeholder={DEFAULT_IP_ACCESS_ROUTING_RULES}
                  />
                </FormControl>
                <FormDescription>
                  {t(
                    'Use one rule per line: ip/dip with IPv4, IPv6, CIDR, IP ranges or geoip:XX; ipversion(4/6); ! negation; fallback; and unknown-country. Actions are direct or reject. Use # for comments. Regions are resolved by the server.'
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
