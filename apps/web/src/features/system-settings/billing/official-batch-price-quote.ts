/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { getServerErrorMessage } from '@/lib/server-error-message'

import { officialModelsDevQuote } from './official-models-dev-quote'
import { mergeQuote, writeOfficialToml } from './official-price-toml'

export type BatchPriceRow = {
  model: string
  sourceModel: string
  provider: string
  providers: string[]
  toml: string
  selected: boolean
  error?: string
}
function hasModel(source: unknown, model: string) {
  if (!source || typeof source !== 'object' || !('models' in source)) {
    return false
  }
  const models = source.models
  return !!models && typeof models === 'object' && Object.hasOwn(models, model)
}
export async function batchQuoteRow(
  catalog: unknown,
  model: string,
  sourceModel = model,
  preferred = ''
): Promise<BatchPriceRow> {
  const providers = Object.entries(
    catalog && typeof catalog === 'object' ? catalog : {}
  )
    .filter(([, source]) => hasModel(source, sourceModel))
    .map(([id]) => id)
    .sort()
  const provider = providers.includes(preferred)
    ? preferred
    : providers.length === 1
      ? providers[0]
      : ''
  const row: BatchPriceRow = {
    model,
    sourceModel,
    providers,
    provider,
    toml: '',
    selected: false,
  }
  if (!provider) {
    return {
      ...row,
      error: providers.length
        ? 'Select provider'
        : 'No matching upstream prices',
    }
  }
  try {
    const quote = officialModelsDevQuote(catalog, sourceModel, provider)
    if (!quote) {
      return { ...row, error: 'No matching upstream prices' }
    }
    const toml = await mergeQuote(model, writeOfficialToml(model), {
      ...quote,
      model,
      source: {
        kind: 'models_dev',
        provider,
        ...(sourceModel !== model ? { source_model: sourceModel } : {}),
      },
    })
    return { ...row, toml, selected: true }
  } catch (cause) {
    return {
      ...row,
      error:
        getServerErrorMessage(cause) ??
        (cause instanceof Error ? cause.message : 'Failed to load data'),
    }
  }
}
