/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { isLosslessNumber } from 'lossless-json'

import { parseNativeDocument, stringifyNativeDocument } from '../../native-api'

export type ChannelOverride = {
  parameters: Record<string, unknown>
  headers: Record<string, string>
  status_codes: Record<string, number>
}

export type OverrideProblems = {
  parameters?: string
  headers?: string
  codes?: string
}

export const PARAMETER_FIELDS = [
  {
    key: 'temperature',
    label: 'Temperature',
    error: 'Enter a number from 0 to 2',
    accepts: (n: number) => n >= 0 && n <= 2,
  },
  {
    key: 'top_p',
    label: 'Top P',
    error: 'Enter a number above 0 and up to 1',
    accepts: (n: number) => n > 0 && n <= 1,
  },
] as const

const JSON_NUMBER = /^-?\d+(\.\d+)?([eE][+-]?\d+)?$/
const TOKEN = /^[a-zA-Z0-9_.-]+$/

export function allowedHeaders(anthropic: boolean): string[] {
  return anthropic
    ? ['user-agent', 'x-client-version', 'anthropic-version', 'anthropic-beta']
    : ['user-agent', 'x-client-version']
}

/** Returns a translation key describing why the value is rejected, if any. */
export function headerProblem(
  key: string,
  value: unknown,
  anthropic: boolean
): string | undefined {
  if (!allowedHeaders(anthropic).includes(key)) {
    return 'Unsupported header for this channel'
  }
  if (
    typeof value !== 'string' ||
    !value.length ||
    value.length > 256 ||
    /[^ -~]/.test(value)
  ) {
    return 'Use printable ASCII, up to 256 characters'
  }
  if (key === 'anthropic-version' && !TOKEN.test(value)) {
    return 'Use letters, digits, dots, underscores and hyphens'
  }
  if (
    key === 'anthropic-beta' &&
    !value.split(',').every((part) => TOKEN.test(part.trim()))
  ) {
    return 'Use letters, digits, dots, underscores and hyphens'
  }
  return undefined
}

export function statusCodeProblem(
  key: string,
  value: unknown
): string | undefined {
  return /^[45]\d{2}$/.test(key) &&
    typeof value === 'number' &&
    Number.isInteger(value) &&
    value >= 400 &&
    value <= 599
    ? undefined
    : 'Use a status code from 400 to 599'
}

export function parametersPath(id: number) {
  return ['channel_overrides', String(id), 'parameters']
}

export function checkParameters(id: number, text: string) {
  const parameters = parseNativeDocument(text, parametersPath(id))
  const rejected = Object.entries(parameters).find(([key, value]) => {
    const n = isLosslessNumber(value) ? Number(value.value) : value
    const field = PARAMETER_FIELDS.find((item) => item.key === key)
    return !field || typeof n !== 'number' || !Number.isFinite(n) || !field.accepts(n)
  })
  if (rejected) {
    const field = PARAMETER_FIELDS.find((item) => item.key === rejected[0])
    throw new Error(field?.error ?? 'Unsupported parameter')
  }
  return parameters
}

export function checkHeaders(text: string, anthropic: boolean) {
  const headers = parseNativeDocument(text)
  for (const [key, value] of Object.entries(headers)) {
    const problem = headerProblem(key, value, anthropic)
    if (problem) throw new Error(problem)
  }
  return headers as Record<string, string>
}

export function checkStatusCodes(text: string) {
  const codes = parseNativeDocument(text)
  for (const [key, value] of Object.entries(codes)) {
    const problem = statusCodeProblem(key, value)
    if (problem) throw new Error(problem)
  }
  return codes as Record<string, number>
}

export function checkedOverrides(
  id: number,
  parameterText: string,
  headerText: string,
  statusText: string,
  anthropic: boolean
): ChannelOverride {
  return {
    parameters: checkParameters(id, parameterText),
    headers: checkHeaders(headerText, anthropic),
    status_codes: checkStatusCodes(statusText),
  }
}

/** Validates each section on its own so the form can point at the culprit. */
export function diagnoseOverrides(
  id: number,
  parameterText: string,
  headerText: string,
  statusText: string,
  anthropic: boolean
): OverrideProblems {
  const problems: OverrideProblems = {}
  const run = (name: keyof OverrideProblems, check: () => unknown) => {
    try {
      check()
    } catch (error) {
      problems[name] =
        error instanceof Error && /^[A-Z]/.test(error.message)
          ? error.message
          : 'Invalid JSON format or values out of allowed range'
    }
  }
  run('parameters', () => checkParameters(id, parameterText))
  run('headers', () => checkHeaders(headerText, anthropic))
  run('codes', () => checkStatusCodes(statusText))
  return problems
}

function readObject(text: string, path: string[] = []) {
  try {
    return parseNativeDocument(text, path)
  } catch {
    return undefined
  }
}

export function readParameterDrafts(id: number, text: string) {
  const parameters = readObject(text, parametersPath(id)) ?? {}
  return Object.fromEntries(
    PARAMETER_FIELDS.map(({ key }) => {
      const value = parameters[key]
      return [
        key,
        isLosslessNumber(value) ? value.value : typeof value === 'number' ? String(value) : '',
      ]
    })
  )
}

/** Writes one parameter into the JSON text; invalid drafts leave it untouched. */
export function writeParameter(
  id: number,
  text: string,
  key: string,
  draft: string
): string {
  const path = parametersPath(id)
  const current = readObject(text, path)
  if (!current) return text
  const next = { ...current }
  if (draft.trim() === '') delete next[key]
  else if (JSON_NUMBER.test(draft.trim())) {
    next[key] = parseNativeDocument(`{"v":${draft.trim()}}`).v
  } else return text
  return stringifyNativeDocument(next, 2, path)
}

export function readHeader(text: string, key: string): string {
  const value = readObject(text)?.[key]
  return typeof value === 'string' ? value : ''
}

export function writeHeader(text: string, key: string, value: string): string {
  const current = readObject(text)
  if (!current) return text
  const next = { ...current }
  if (value === '') delete next[key]
  else next[key] = value
  return stringifyNativeDocument(next, 2)
}

export type StatusRow = { from: string; to: string }

export function readStatusRows(text: string): StatusRow[] {
  return Object.entries(readObject(text) ?? {}).map(([from, to]) => ({
    from,
    to: typeof to === 'number' || isLosslessNumber(to) ? String(isLosslessNumber(to) ? to.value : to) : '',
  }))
}

/** Rows with a blank side are kept in the draft but omitted from the JSON. */
export function writeStatusRows(rows: StatusRow[]): string {
  const mapping: Record<string, number> = {}
  for (const { from, to } of rows) {
    if (from.trim() === '' || !/^\d+$/.test(to.trim())) continue
    mapping[from.trim()] = Number(to.trim())
  }
  return stringifyNativeDocument(mapping, 2)
}
