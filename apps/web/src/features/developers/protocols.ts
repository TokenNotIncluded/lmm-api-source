/* Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later. */
export type Protocol = 'chat' | 'messages' | 'gemini'

export const PROTOCOLS: readonly {
  id: Protocol
  label: string
  path: string
  shape: 'openai' | 'anthropic' | 'gemini'
}[] = [
  {
    id: 'chat',
    label: 'Chat Completions',
    path: '/v1/chat/completions',
    shape: 'openai',
  },
  {
    id: 'messages',
    label: 'Claude Messages',
    path: '/v1/messages',
    shape: 'anthropic',
  },
  {
    id: 'gemini',
    label: 'Gemini',
    path: '/v1beta/models/{model}:generateContent',
    shape: 'gemini',
  },
]
