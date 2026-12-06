/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useTranslation } from 'react-i18next'

import {
  features,
  type Feature,
  type Result,
  type Observations,
} from './settings-observations'

export function PluginSettingsObservations({
  name,
  observations,
  enabled,
}: {
  name: string
  observations: Observations
  enabled: boolean
}) {
  const { t } = useTranslation()
  const owner: readonly Feature[] = Object.hasOwn(features, name)
    ? features[name as keyof typeof features]
    : []
  const labels: Record<Feature, string> = {
    toolReview: t('Market AI first review'),
    storeReview: t('Market AI first review'),
    merchantConfig: t('Merchant store'),
    scripts: t('Published scripts'),
    rewards: t('Check-in rewards'),
    links: t('Promotion links'),
    assistantRoute: t('AI assistant'),
    activations: t('Temporary activations'),
  }
  const results: Record<Result, string> = {
    missingApi: t('Settings endpoint not found'),
    readFailed: t('Failed to load settings'),
    noFunding: t('Reward funding unavailable'),
    noPurchases: t('Purchases unavailable'),
    noRoute: t('The shared AI review route is unavailable'),
    needsSetup: t('Not configured'),
    off: t('Disabled'),
    configured: t('Configured'),
    available: t('Available'),
    funded: t('Reward funding available'),
  }
  const observed = owner.filter((feature) => observations[feature])
  if (!observed.length) {
    return enabled ? (
      <p className='text-muted-foreground text-xs'>
        {t('Service availability unverified')}
      </p>
    ) : null
  }
  return (
    <dl className='grid gap-2 text-sm'>
      {observed.map((feature) => {
        const item = observations[feature]!
        return (
          <div key={feature}>
            <dt className='font-medium'>{labels[feature]}</dt>
            <dd>
              {results[item.result]}
              {item.writable !== undefined && (
                <>
                  {' '}
                  · {item.writable ? t('Settings editable') : t('Read-only')}
                </>
              )}
              <small className='text-muted-foreground ms-2'>
                {t('Last checked: {{time}}', {
                  time: new Date(item.checkedAt).toLocaleString(),
                })}
              </small>
            </dd>
          </div>
        )
      })}
    </dl>
  )
}
