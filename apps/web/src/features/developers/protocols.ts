/* Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later. */
import type { TFunction } from 'i18next'

import { ENDPOINT_TYPES } from '@/features/pricing/constants'

import type { RequestShape } from './request-snippet'

export type Protocol = 'responses' | 'chat' | 'messages' | 'gemini'

export function getProtocols(t: TFunction): readonly {
  id: Protocol
  label: string
  path: string
  shape: RequestShape
  endpoint: string
}[] {
  return [
    {
      id: 'responses',
      label: t('OpenAI Responses'),
      path: '/v1/responses',
      shape: 'responses',
      endpoint: ENDPOINT_TYPES.OPENAI_RESPONSE,
    },
    {
      id: 'chat',
      label: 'Chat Completions',
      path: '/v1/chat/completions',
      shape: 'openai',
      endpoint: ENDPOINT_TYPES.OPENAI,
    },
    {
      id: 'messages',
      label: 'Claude Messages',
      path: '/v1/messages',
      shape: 'anthropic',
      endpoint: ENDPOINT_TYPES.ANTHROPIC,
    },
    {
      id: 'gemini',
      label: 'Gemini',
      path: '/v1beta/models/{model}:generateContent',
      shape: 'gemini',
      endpoint: ENDPOINT_TYPES.GEMINI,
    },
  ]
}
