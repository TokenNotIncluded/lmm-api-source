/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { Plus, X } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import type { PolicyFormProps } from '@/features/system-settings/models/native-policy-section'

import { stringifyNativeDocument } from '../../native-api'
import {
  PARAMETER_FIELDS,
  allowedHeaders,
  checkedOverrides,
  diagnoseOverrides,
  headerProblem,
  parametersPath,
  readHeader,
  readParameterDrafts,
  readStatusRows,
  statusCodeProblem,
  writeHeader,
  writeParameter,
  writeStatusRows,
  type ChannelOverride,
  type OverrideProblems,
  type StatusRow,
} from './native-channel-override-model'

export type ChannelRules = Record<number, ChannelOverride>

const empty: ChannelOverride = { parameters: {}, headers: {}, status_codes: {} }

function FieldError({ id, message }: { id: string; message?: string }) {
  const { t } = useTranslation()
  if (!message) return null
  return (
    <p id={id} className='text-destructive text-xs'>
      {t(message)}
    </p>
  )
}

function Group({
  title,
  hint,
  children,
}: {
  title: string
  hint?: string
  children: ReactNode
}) {
  const { t } = useTranslation()
  return (
    <fieldset className='min-w-0 space-y-3 border-t pt-4 first:border-t-0 first:pt-0'>
      <legend className='text-sm font-semibold'>{t(title)}</legend>
      {hint && <p className='text-muted-foreground text-xs'>{hint}</p>}
      {children}
    </fieldset>
  )
}

export function OverrideForm({
  policy,
  preview,
  busy,
  id,
  anthropic,
}: PolicyFormProps<ChannelRules> & { id: number; anthropic: boolean }) {
  const { t } = useTranslation()
  const current = policy[id] ?? empty
  // Keep fractional tokens on the same exact JSON path as the routing document.
  const [parameters, setParameters] = useState(() =>
    stringifyNativeDocument(current.parameters, 2, parametersPath(id))
  )
  const [headers, setHeaders] = useState(() =>
    stringifyNativeDocument(current.headers, 2)
  )
  const [codes, setCodes] = useState(() =>
    stringifyNativeDocument(current.status_codes, 2)
  )
  const [drafts, setDrafts] = useState(() =>
    readParameterDrafts(id, parameters)
  )
  const [rows, setRows] = useState<StatusRow[]>(() => readStatusRows(codes))
  const [error, setError] = useState(false)
  const [problems, setProblems] = useState<OverrideProblems>({})

  const changeRows = (next: StatusRow[]) => {
    setRows(next)
    setCodes(writeStatusRows(next))
  }
  const rawFields = [
    {
      label: 'Parameters',
      value: parameters,
      onChange: (text: string) => {
        setParameters(text)
        setDrafts(readParameterDrafts(id, text))
      },
    },
    {
      label: 'Header Override',
      value: headers,
      onChange: setHeaders,
    },
    {
      label: 'Status Code Mapping',
      value: codes,
      onChange: (text: string) => {
        setCodes(text)
        setRows(readStatusRows(text))
      },
    },
  ]
  const fieldId = (name: string) => `channel-override-${id}-${name}`

  return (
    <form
      className='space-y-5'
      onSubmit={async (event) => {
        event.preventDefault()
        try {
          const next = { ...policy }
          const override = checkedOverrides(
            id,
            parameters,
            headers,
            codes,
            anthropic
          )
          if (Object.values(override).some((map) => Object.keys(map).length)) {
            next[id] = override
          } else delete next[id]
          setError(false)
          setProblems({})
          await preview(next)
        } catch {
          setError(true)
          setProblems(diagnoseOverrides(id, parameters, headers, codes, anthropic))
        }
      }}
    >
      <Group
        title='Parameters'
        hint={t('Leave a field empty to keep the upstream default.')}
      >
        <div className='grid gap-4 sm:grid-cols-2'>
          {PARAMETER_FIELDS.map(({ key, label, accepts, error: message }) => {
            const draft = drafts[key] ?? ''
            const n = Number(draft)
            const invalid =
              draft.trim() !== '' && !(Number.isFinite(n) && accepts(n))
            return (
              <div key={key} className='space-y-1.5'>
                <Label htmlFor={fieldId(key)}>{t(label)}</Label>
                <Input
                  id={fieldId(key)}
                  type='number'
                  step='any'
                  inputMode='decimal'
                  className='min-h-11 tabular-nums'
                  value={draft}
                  disabled={busy}
                  aria-invalid={invalid || undefined}
                  aria-describedby={invalid ? `${fieldId(key)}-error` : undefined}
                  onChange={(e) => {
                    const value = e.target.value
                    setDrafts({ ...drafts, [key]: value })
                    setParameters(writeParameter(id, parameters, key, value))
                  }}
                />
                <FieldError
                  id={`${fieldId(key)}-error`}
                  message={invalid ? message : undefined}
                />
              </div>
            )
          })}
        </div>
        <FieldError id={fieldId('parameters-error')} message={problems.parameters} />
      </Group>

      <Group title='Header Override'>
        <div className='grid gap-4 sm:grid-cols-2'>
          {allowedHeaders(anthropic).map((name) => {
            const value = readHeader(headers, name)
            const problem = value ? headerProblem(name, value, anthropic) : undefined
            return (
              <div key={name} className='min-w-0 space-y-1.5'>
                <Label htmlFor={fieldId(name)} className='font-mono text-xs'>
                  {name}
                </Label>
                <Input
                  id={fieldId(name)}
                  className='min-h-11'
                  autoComplete='off'
                  spellCheck={false}
                  value={value}
                  disabled={busy}
                  aria-invalid={problem ? true : undefined}
                  aria-describedby={problem ? `${fieldId(name)}-error` : undefined}
                  onChange={(e) =>
                    setHeaders(writeHeader(headers, name, e.target.value))
                  }
                />
                <FieldError id={`${fieldId(name)}-error`} message={problem} />
              </div>
            )
          })}
        </div>
        <FieldError id={fieldId('headers-error')} message={problems.headers} />
      </Group>

      <Group
        title='Status Code Mapping'
        hint={t('Rewrite an upstream error status before it reaches the client.')}
      >
        {rows.length === 0 && (
          <p className='text-muted-foreground text-sm'>
            {t('No status code mappings')}
          </p>
        )}
        {rows.map((row, index) => {
          const problem =
            row.from && row.to
              ? (statusCodeProblem(row.from.trim(), Number(row.to)) ??
                undefined)
              : undefined
          return (
            <div key={index} className='space-y-1.5'>
              <div className='flex items-end gap-2'>
                <div className='min-w-0 flex-1 space-y-1.5'>
                  <Label htmlFor={fieldId(`code-from-${index}`)} className='text-xs'>
                    {t('Upstream status code')}
                  </Label>
                  <Input
                    id={fieldId(`code-from-${index}`)}
                    inputMode='numeric'
                    className='min-h-11 tabular-nums'
                    value={row.from}
                    disabled={busy}
                    aria-invalid={problem ? true : undefined}
                    onChange={(e) =>
                      changeRows(
                        rows.map((item, i) =>
                          i === index ? { ...item, from: e.target.value } : item
                        )
                      )
                    }
                  />
                </div>
                <div className='min-w-0 flex-1 space-y-1.5'>
                  <Label htmlFor={fieldId(`code-to-${index}`)} className='text-xs'>
                    {t('Replace with')}
                  </Label>
                  <Input
                    id={fieldId(`code-to-${index}`)}
                    inputMode='numeric'
                    className='min-h-11 tabular-nums'
                    value={row.to}
                    disabled={busy}
                    aria-invalid={problem ? true : undefined}
                    onChange={(e) =>
                      changeRows(
                        rows.map((item, i) =>
                          i === index ? { ...item, to: e.target.value } : item
                        )
                      )
                    }
                  />
                </div>
                <Button
                  type='button'
                  variant='ghost'
                  size='icon'
                  className='size-11 shrink-0'
                  aria-label={t('Remove')}
                  disabled={busy}
                  onClick={() => changeRows(rows.filter((_, i) => i !== index))}
                >
                  <X aria-hidden='true' className='size-4' />
                </Button>
              </div>
              <FieldError id={fieldId(`code-error-${index}`)} message={problem} />
            </div>
          )
        })}
        <Button
          type='button'
          variant='outline'
          className='min-h-11'
          disabled={busy}
          onClick={() => setRows([...rows, { from: '', to: '' }])}
        >
          <Plus aria-hidden='true' className='size-4' />
          {t('Add mapping')}
        </Button>
        <FieldError id={fieldId('codes-error')} message={problems.codes} />
      </Group>

      <details className='border-t pt-3'>
        <summary className='min-h-11 cursor-pointer py-2 text-sm font-medium'>
          {t('Raw JSON Configuration')}
        </summary>
        <div className='space-y-4 pt-2'>
          {rawFields.map(({ label, value, onChange }) => (
            <div className='space-y-1' key={label}>
              <Label htmlFor={fieldId(label)}>{t(label)}</Label>
              <Textarea
                id={fieldId(label)}
                rows={3}
                spellCheck={false}
                className='font-mono text-xs'
                value={value}
                onChange={(e) => onChange(e.target.value)}
              />
            </div>
          ))}
        </div>
      </details>
      {error && (
        <p role='alert' className='text-destructive text-sm'>
          {t('Invalid JSON format or values out of allowed range')}
        </p>
      )}
      <Button type='submit' className='min-h-11' disabled={busy}>
        {t('Preview changes')}
      </Button>
    </form>
  )
}
