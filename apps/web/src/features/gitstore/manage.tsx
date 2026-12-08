/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useInfiniteQuery, useQueryClient } from '@tanstack/react-query'
import { useRef, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'

import { gitStoreApi, isDefiniteFailure } from './api'
import { creditAmount, requestKey, stockItems, utf8Bytes } from './request-state'
import { Amount, CopyValue, GitStoreInputError, PaymentMethod, RequestError } from './shared'
import { GitStoreStock } from './stock'
import type { AuthScope, GitStoreConfig, Product, ProductRecord, ProductInput, VoucherBatch, WorkflowStep } from './types'

type DraftStep = { id: string; type: WorkflowStep['type']; text: string; file: File | null }
type SavePlan = {
  input: Omit<ProductInput, 'steps' | 'request_key'>
  steps: DraftStep[]
  inventory: string[]
  createKey: string
  stockKey: string
  publishKey: string
  uploads: Record<string, string>
  uploadKeys: Record<string, string>
  product?: ProductRecord
  stockSaved: boolean
}
function emptyStep(): DraftStep { return { id: requestKey(), type: 'text', text: '', file: null } }

export function GitStoreManage({ scope, config, active }: { scope: AuthScope; config?: GitStoreConfig; active: boolean }) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const ownKey = ['gitstore', scope.userId, scope.sessionId, 'products', 'own']
  const products = useInfiniteQuery({
    queryKey: ownKey, initialPageParam: '', queryFn: ({ pageParam }) => gitStoreApi.products(scope, true, pageParam),
    getNextPageParam: (page) => page.next || undefined, enabled: active, retry: false, refetchOnWindowFocus: false,
  })
  const items = products.data?.pages.flatMap((page) => page.items) ?? []
  const [title, setTitle] = useState('')
  const [description, setDescription] = useState('')
  const [price, setPrice] = useState('0')
  const [steps, setSteps] = useState<DraftStep[]>(() => [emptyStep()])
  const [inventory, setInventory] = useState('')
  const [methods, setMethods] = useState<string[]>(['balance'])
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const [saved, setSaved] = useState(false)
  const [draftProductId, setDraftProductId] = useState<string | undefined>()
  const [existingStock, setExistingStock] = useState(false)
  const [editorExpanded, setEditorExpanded] = useState<boolean | null>(null)
  const plan = useRef<SavePlan | null>(null)
  const activeSave = useRef(false)
  const methodOptions = config?.payment_methods ?? (config?.payments_available ? [{ id: 'balance', label: t('Account balance'), kind: 'balance' as const }] : [])
  const unique = steps.some((step) => step.type === 'unique_stock')
  const locked = busy || plan.current !== null
  const editorOpen = editorExpanded ?? (items.length === 0)
  function updateStep(id: string, value: Partial<DraftStep>) {
    setSteps((current) => current.map((step) => step.id === id ? { ...step, ...value } : step))
    setSaved(false)
  }
  async function save(event: FormEvent) {
    event.preventDefault()
    if (activeSave.current || !config) return
    setError(null)
    setSaved(false)
    if (!plan.current) {
      const amount = creditAmount(price)
      const stock = unique ? (existingStock && !inventory.trim() ? [] : stockItems(inventory)) : []
      const selected = methods.filter((method) => methodOptions.some((option) => option.id === method))
      let validation: string | null = null
      if (!title.trim() || utf8Bytes(title.trim()) > 200 || utf8Bytes(description.trim()) > 8000 || title.includes('\0') || description.includes('\0')) validation = 'Use a title up to 200 bytes and a description up to 8,000 bytes.'
      else if (amount === null) validation = 'Enter a whole number of credits.'
      else if (amount > 0 && (!config.payments_available || !selected.length)) validation = 'Choose an available payment method for a paid product.'
      else if (!stock) validation = 'Add up to 1,000 unique codes, with at most 32 KB per code and 1 MB in total.'
      else if (!steps.length || steps.length > 16 || steps.some((step) => !config.workflow_steps.includes(step.type) ||
        (step.type === 'text' && (!step.text.trim() || step.text.includes('\0') || utf8Bytes(step.text) > 32768)) ||
        (step.type === 'file' && (!step.file || step.file.size > config.max_file_bytes)))) validation = 'Check delivery steps, text length, and file size before publishing.'
      if (validation || amount === null || !stock) { setError(new GitStoreInputError(validation ?? 'Enter a whole number of credits.')); return }
      plan.current = {
        input: { ...(draftProductId ? { id: draftProductId } : {}), title: title.trim(), description: description.trim(), price: { amount, unit: 'credits' }, payment_methods: selected.length ? selected : ['balance'], published: false },
        steps: steps.map((step) => ({ ...step })), inventory: stock,
        createKey: requestKey(), stockKey: requestKey(), publishKey: requestKey(), uploads: {}, uploadKeys: Object.fromEntries(steps.map((step) => [step.id, requestKey()])), stockSaved: false,
      }
    }
    const current = plan.current
    activeSave.current = true
    setBusy(true)
    try {
      const workflow: WorkflowStep[] = []
      for (const step of current.steps) {
        if (step.type === 'file') {
          if (!current.uploads[step.id]) {
            const file = await gitStoreApi.upload(scope, step.file!, current.uploadKeys[step.id])
            current.uploads[step.id] = file.id
          }
          workflow.push({ type: 'file', file_id: current.uploads[step.id] })
        } else if (step.type === 'text') workflow.push({ type: 'text', text: step.text })
        else workflow.push({ type: 'unique_stock' })
      }
      if (!current.product) current.product = await gitStoreApi.saveProduct(scope, { ...current.input, steps: workflow, request_key: current.createKey })
      if (current.inventory.length && !current.stockSaved) {
        await gitStoreApi.stock(scope, current.product.id, current.inventory, current.stockKey)
        current.stockSaved = true
      }
      await gitStoreApi.saveProduct(scope, { ...current.input, id: current.product.id, steps: workflow, published: true, request_key: current.publishKey })
      plan.current = null
      setTitle(''); setDescription(''); setPrice('0'); setInventory(''); setSteps([emptyStep()]); setDraftProductId(undefined); setExistingStock(false); setSaved(true)
      setEditorExpanded(false)
      void client.invalidateQueries({ queryKey: ['gitstore', scope.userId, scope.sessionId, 'products'] })
    } catch (failure) {
      setError(failure)
      if (isDefiniteFailure(failure)) {
        setDraftProductId(current.product?.id ?? current.input.id)
        if (current.stockSaved) { setExistingStock(true); setInventory('') }
        plan.current = null
      }
    }
    finally { activeSave.current = false; setBusy(false) }
  }
  return <div className='space-y-10'>
    <section className='space-y-5' aria-labelledby='gitstore-products-heading'>
      <div className='flex flex-wrap items-center justify-between gap-3'>
        <h2 id='gitstore-products-heading' className='text-lg font-semibold'>{t('My products')}</h2>
        <div className='flex flex-wrap gap-2'>
          <Button type='button' variant='outline' disabled={locked} aria-expanded={editorOpen} aria-controls='gitstore-product-editor' onClick={() => setEditorExpanded(!editorOpen)}>{t('Publish a product')}</Button>
          <Button type='button' variant='ghost' disabled={products.isFetching} onClick={() => void products.refetch()}>{t('Refresh stock')}</Button>
        </div>
      </div>
      <RequestError error={products.error} />
      {saved && <p role='status' className='text-success text-sm'>{t('Product published')}</p>}
      <div className='divide-y'>{items.map((product) => <article key={product.id} className='space-y-4 py-5'>
        <div className='flex flex-wrap items-center justify-between gap-3'><div className='min-w-0 space-y-1'><h3 className='break-words font-medium'>{product.title}</h3><p className='text-muted-foreground text-xs'>{t(product.published ? 'Published' : 'Draft')}</p><p className='text-muted-foreground text-sm'>{t(product.available < 0 ? 'No stock limit' : 'Remaining stock: {{count}}', { count: product.available })}</p></div><Amount value={product.price} /></div>
        {product.available >= 0 && <GitStoreStock scope={scope} productId={product.id} />}
      </article>)}</div>
      {products.hasNextPage && <Button variant='outline' disabled={products.isFetchingNextPage} onClick={() => void products.fetchNextPage()}>{t('Load more')}</Button>}
    </section>
    <form id='gitstore-product-editor' hidden={!editorOpen} onFocusCapture={() => setEditorExpanded(true)} onSubmit={(event) => void save(event)} className='max-w-3xl space-y-6'>
      <div className='space-y-1'><h2 className='text-lg font-semibold'>{t('Publish a product')}</h2><p className='text-muted-foreground text-sm'>{t('Add what the buyer receives, then publish. Delivery follows these steps in order.')}</p></div>
      <div className='grid gap-5 sm:grid-cols-2'>
        <div className='space-y-2'><Label htmlFor='gitstore-title'>{t('Title')}</Label><Input id='gitstore-title' required maxLength={200} value={title} disabled={locked} onChange={(event) => setTitle(event.target.value)} /></div>
        <div className='space-y-2'><Label htmlFor='gitstore-price'>{t('Price (whole credits)')}</Label><Input id='gitstore-price' type='number' min={0} step={1} required value={price} disabled={locked} onChange={(event) => setPrice(event.target.value)} /></div>
        <div className='space-y-2 sm:col-span-2'><Label htmlFor='gitstore-description'>{t('Description')}</Label><Textarea id='gitstore-description' rows={3} value={description} disabled={locked} onChange={(event) => setDescription(event.target.value)} /></div>
      </div>
      {methodOptions.length > 0 && <fieldset disabled={locked} className='space-y-3'>
        <legend className='mb-3 text-sm font-medium'>{t('Payment methods')}</legend>
        <div className='flex flex-wrap gap-x-6 gap-y-3'>{methodOptions.map((method) => <label key={method.id} className='flex items-center gap-2 text-sm'><input type='checkbox' checked={methods.includes(method.id)} onChange={(event) => setMethods((current) => event.target.checked ? [...current, method.id] : current.filter((value) => value !== method.id))} /><PaymentMethod value={method.id} label={method.label} /></label>)}</div>
      </fieldset>}
      <p className='text-muted-foreground text-sm'>{t('Balance sale proceeds are credited after fees and can only be spent on the platform. They cannot be transferred or withdrawn.')}</p>
      <div className='space-y-4'>
        <h3 className='text-sm font-semibold'>{t('Delivery workflow')}</h3>
        {steps.map((step, index) => <section key={step.id} className='bg-muted/40 space-y-4 rounded-xl p-4'>
          <div className='flex flex-wrap items-end justify-between gap-3'>
            <div className='min-w-0 flex-1 space-y-2'>
              <Label htmlFor={`gitstore-step-${step.id}`}>{t('Step {{number}}', { number: index + 1 })}</Label>
              <select id={`gitstore-step-${step.id}`} className='border-input bg-background min-h-11 w-full rounded-md border px-3 text-sm' value={step.type} disabled={locked} onChange={(event) => updateStep(step.id, { type: event.target.value as DraftStep['type'] })}>
                <option value='text' disabled={!config?.workflow_steps.includes('text')}>{t('Text delivery')}</option>
                <option value='file' disabled={!config?.workflow_steps.includes('file')}>{t('File delivery')}</option>
                <option value='unique_stock' disabled={!config?.workflow_steps.includes('unique_stock') || (unique && step.type !== 'unique_stock')}>{t('Unique codes')}</option>
              </select>
            </div>
            <Button type='button' variant='ghost' disabled={locked || steps.length === 1} onClick={() => setSteps((current) => current.filter((value) => value.id !== step.id))}>{t('Remove')}</Button>
          </div>
          {step.type === 'text' && <Textarea aria-label={t('Delivery text')} rows={4} value={step.text} disabled={locked} onChange={(event) => updateStep(step.id, { text: event.target.value })} />}
          {step.type === 'file' && <div className='space-y-2'><Input aria-label={t('Delivery file')} type='file' disabled={locked} onChange={(event) => updateStep(step.id, { file: event.target.files?.[0] ?? null })} /><p className='text-muted-foreground text-xs'>{t('Maximum file size: {{size}} MB.', { size: config ? config.max_file_bytes / 1024 / 1024 : '—' })}</p></div>}
          {step.type === 'unique_stock' && <div className='space-y-2'><Textarea aria-label={t('Unique codes')} rows={5} value={inventory} disabled={locked} onChange={(event) => setInventory(event.target.value)} /><p className='text-muted-foreground text-xs'>{t('One unique code per line. Each code is delivered once.')}</p></div>}
        </section>)}
        <Button type='button' variant='outline' disabled={locked || steps.length >= 16} onClick={() => setSteps((current) => [...current, emptyStep()])}>{t('Add delivery step')}</Button>
      </div>
      <RequestError error={error} />
      {plan.current && !busy && <p role='status' className='text-muted-foreground text-sm'>{t('Your draft is preserved. Resume saving to finish publishing.')}</p>}
      <Button type='submit' disabled={busy || !config}>{t(busy ? 'Saving...' : plan.current ? 'Resume saving' : 'Publish product')}</Button>
    </form>
    {items.length > 0 && <VoucherIssuer scope={scope} products={items} />}
  </div>
}
function VoucherIssuer({ scope, products }: { scope: AuthScope; products: Product[] }) {
  const { t } = useTranslation()
  const [productId, setProductId] = useState(products[0].id)
  const [count, setCount] = useState('1')
  const [result, setResult] = useState<VoucherBatch | null>(null)
  const [error, setError] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  const request = useRef<{ productId: string; count: number; key: string } | null>(null)
  const active = useRef(false)
  async function issue(event: FormEvent) {
    event.preventDefault()
    if (active.current || result) return
    const amount = Number(count)
    if (!Number.isSafeInteger(amount) || amount < 1 || amount > 1000) return
    request.current ??= { productId, count: amount, key: requestKey() }
    active.current = true
    setBusy(true)
    setError(null)
    try { setResult(await gitStoreApi.issue(scope, request.current.productId, request.current.count, request.current.key)) }
    catch (failure) { setError(failure); if (isDefiniteFailure(failure)) request.current = null }
    finally { active.current = false; setBusy(false) }
  }
  return <form onSubmit={(event) => void issue(event)} className='max-w-3xl space-y-4 border-t pt-6'>
    <h3 className='text-base font-semibold'>{t('Issue vouchers')}</h3>
    <p className='text-muted-foreground text-sm'>{t('Each voucher collects one product. Share it only with the intended recipient.')}</p>
    <div className='grid gap-4 sm:grid-cols-2'>
      <div className='space-y-2'><Label htmlFor='gitstore-voucher-product'>{t('Product')}</Label><select id='gitstore-voucher-product' className='border-input bg-background min-h-11 w-full rounded-md border px-3 text-sm' value={productId} disabled={busy || request.current !== null} onChange={(event) => setProductId(event.target.value)}>{products.map((product) => <option key={product.id} value={product.id}>{product.title}</option>)}</select></div>
      <div className='space-y-2'><Label htmlFor='gitstore-voucher-count'>{t('Number of vouchers')}</Label><Input id='gitstore-voucher-count' type='number' min={1} max={1000} step={1} value={count} disabled={busy || request.current !== null} onChange={(event) => setCount(event.target.value)} /></div>
    </div>
    <RequestError error={error} />
    {result ? <div className='space-y-4'><div className='space-y-2'>{result.vouchers.map((voucher) => <div key={voucher.id} className='flex flex-wrap items-center justify-between gap-3'><code className='break-all text-sm'>{voucher.code}</code><CopyValue value={voucher.code} /></div>)}</div><Button type='button' variant='outline' onClick={() => { setResult(null); request.current = null }}>{t('Issue another batch')}</Button></div>
      : <Button type='submit' disabled={busy}>{t(busy ? 'Submitting...' : request.current ? 'Resume original request' : 'Issue vouchers')}</Button>}
  </form>
}
