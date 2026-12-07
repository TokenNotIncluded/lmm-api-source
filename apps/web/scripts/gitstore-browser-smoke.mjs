/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
// Browser acceptance against the real Web bundle with synthetic HTTP responses.
// All API and external traffic is intercepted; no payment or production write occurs.
import assert from 'node:assert/strict'

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright')
const base = new URL(process.env.GITSTORE_REVIEW_URL ?? 'http://127.0.0.1:4174')
assert.equal(base.protocol, 'http:')
assert.ok(['127.0.0.1', 'localhost', '[::1]'].includes(base.hostname))
const origin = base.origin
const now = Math.floor(Date.now() / 1000)
const bundle = {
  access_token: 'synthetic-gitstore-access', token_type: 'Bearer', access_expires_at: now + 3600,
  user: { id: 17, username: 'synthetic-buyer', display_name: 'Synthetic buyer', role: 1, wallet_unit: 'credits', quota: 10000 },
  session: { sid: 'synthetic-gitstore-session', current: true, login_method: 'test', ip: '127.0.0.1', user_agent: 'chromium', created_at: now, last_active_at: now, expires_at: now + 3600 },
}
const product = { id: 'a'.repeat(64), owner_id: 23, title: 'Synthetic digital product', description: 'A text, file, and unique code delivery.', kind: 'workflow', price: { amount: 100, unit: 'credits' }, payment_methods: ['balance', 'seller_epay'], published: true, available: 10 }
const config = { max_file_bytes: 16 * 1024 * 1024, workflow_steps: ['text', 'file', 'unique_stock'], payments_available: true, payment_methods: [{ id: 'balance', label: 'Account balance', kind: 'balance' }, { id: 'seller_epay', label: 'Seller payment provider', kind: 'seller' }] }
const file = { id: 'b'.repeat(64), filename: 'synthetic.txt', content_type: 'text/plain', size: 15 }
const browser = await chromium.launch({ headless: true })
try {
  const context = await browser.newContext({ reducedMotion: 'reduce', viewport: { width: 1280, height: 900 } })
  await context.addInitScript(() => {
    localStorage.setItem('i18nextLng', 'en')
    localStorage.setItem('lmm:source-consent:v2', 'no')
  })
  const writes = []
  const receipts = new Map()
  const requests = new Map()
  let created = null
  let merchant = { revision: 0, enabled: false, merchant_id: '', endpoint: '', payment_type: 'alipay', currency: 'CNY', credits_per_minor: 1, max_order_credits: 1000, key_configured: false, fee_authorized: false, fee_basis_points: 500, payment_method: 'seller_epay' }
  function delivery(id, method) {
    return { id, product_id: product.id, product_title: product.title, seller_id: 23, buyer_id: 17, quantity: 1, total: product.price, fee_amount: 5, seller_amount: 95, payment_method: 'balance', state: 'fulfilled', method, recipient: 'age1syntheticrecipient', parts: [{ type: 'text', text: 'Synthetic delivery text' }, { type: 'unique_stock', text: 'SYNTHETIC-UNIQUE-ONE' }, { type: 'file', file }] }
  }
  await context.route('**/*', async (route) => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin !== origin) return route.abort('blockedbyclient')
    if (!url.pathname.startsWith('/api/')) return route.continue()
    const send = (data, status = 200) => route.fulfill({ status, json: { success: true, data } })
    const fail = (status, message) => route.fulfill({ status, json: { success: false, message } })
    if (url.pathname === '/api/setup') return send({ status: true })
    if (url.pathname === '/api/status') return send({ system_name: 'LMM API' })
    if (url.pathname === '/api/user/auth/refresh') return send(bundle)
    if (url.pathname === '/api/user/self') return send(bundle.user)
    if (url.pathname === '/api/user/self/announcements') return send([])
    if (url.pathname === '/api/user/self/handle') return send({ handle: bundle.user.username, needs_setup: false, next_change_at: null })
    if (url.pathname === '/api/notice') return send('')
    if (url.pathname.startsWith('/api/gitstore') || url.pathname.startsWith('/api/git-store')) {
      assert.equal(request.headers().authorization, `Bearer ${bundle.access_token}`)
    }
    if (url.pathname === '/api/gitstore/config') return send(config)
    if (url.pathname === '/api/gitstore/products' && request.method() === 'GET') return send({ items: url.searchParams.get('own') === 'true' ? (created ? [created] : []) : [product, ...(created?.published ? [created] : [])], next: '' })
    if (url.pathname === `/api/gitstore/products/${product.id}/quote`) {
      const external = url.searchParams.get('payment_method') === 'seller_epay'
      return send({ product_id: product.id, quantity: Number(url.searchParams.get('quantity')), payment_method: external ? 'seller_epay' : 'balance', subtotal: product.price, total: product.price, fee: { amount: 5, unit: 'credits' }, seller_net: { amount: 95, unit: 'credits' }, quote_id: 'synthetic-bound-quote', expires_at: now + 600, ...(external ? { provider_amount_minor: 25, provider_currency: 'CNY' } : {}) })
    }
    if (url.pathname === '/api/gitstore/orders' && request.method() === 'POST') {
      const body = request.postDataJSON()
      writes.push({ path: url.pathname, method: request.method(), body })
      assert.equal(body.quote_id, 'synthetic-bound-quote')
      const value = delivery('c'.repeat(64), 'provider')
      receipts.set(value.id, value)
      requests.set(`order:${body.request_key}`, value)
      // The server committed, but the acknowledgement was lost.
      return route.abort('connectionreset')
    }
    if (url.pathname === '/api/gitstore/redeem') {
      const body = request.postDataJSON()
      writes.push({ path: url.pathname, method: request.method(), body })
      assert.equal(body.code, 'SYNTHETIC-VOUCHER-PRIVATE')
      const value = delivery('d'.repeat(64), 'voucher')
      receipts.set(value.id, value)
      requests.set(`redeem:${body.request_key}`, value)
      return route.abort('connectionreset')
    }
    if (url.pathname === '/api/gitstore/orders/lookup') {
      const value = requests.get(`${url.searchParams.get('kind')}:${url.searchParams.get('request_key')}`)
      return value ? send(value) : fail(404, 'not_found')
    }
    if (url.pathname === '/api/gitstore/orders') return send({ items: [...receipts.values()].map(({ parts, ...order }) => order), next: '' })
    if (/^\/api\/gitstore\/orders\/[^/]+\/files\//.test(url.pathname)) return route.fulfill({ contentType: 'application/octet-stream', headers: { 'content-disposition': 'attachment; filename="synthetic.txt"' }, body: 'synthetic-bytes' })
    if (/^\/api\/gitstore\/orders\/[^/]+$/.test(url.pathname)) {
      const value = receipts.get(url.pathname.split('/').at(-1))
      return value ? send(value) : fail(404, 'not_found')
    }
    if (url.pathname === '/api/gitstore/files') {
      assert.ok(request.headers()['idempotency-key'])
      assert.equal(request.postDataBuffer().toString(), 'private-file-body')
      writes.push({ path: url.pathname, method: request.method(), key: request.headers()['idempotency-key'] })
      return send(file)
    }
    if (url.pathname === '/api/gitstore/products' && request.method() === 'POST') {
      const body = request.postDataJSON()
      writes.push({ path: url.pathname, method: request.method(), body })
      assert.deepEqual(body.steps.map((step) => step.type), ['text', 'file', 'unique_stock'])
      assert.equal(body.steps[1].file_id, file.id)
      created = { ...body, id: 'e'.repeat(64), owner_id: 17, kind: 'workflow', available: 2 }
      return send(created)
    }
    if (url.pathname === `/api/gitstore/products/${'e'.repeat(64)}/stock`) {
      const body = request.postDataJSON()
      assert.deepEqual(body.items, ['PRIVATE-STOCK-ONE', 'PRIVATE-STOCK-TWO'])
      writes.push({ path: url.pathname, method: request.method(), body })
      return send({ imported: 2 })
    }
    if (url.pathname === `/api/gitstore/products/${'e'.repeat(64)}/vouchers`) {
      const body = request.postDataJSON()
      writes.push({ path: url.pathname, method: request.method(), body })
      assert.equal(body.count, 2)
      return send({ product_id: created.id, quantity: 1, vouchers: [{ id: 'voucher-one', code: 'ISSUED-ONE' }, { id: 'voucher-two', code: 'ISSUED-TWO' }] })
    }
    if (url.pathname === '/api/git-store/merchant/payment') {
      if (request.method() === 'GET') return send(merchant)
      const body = request.postDataJSON()
      writes.push({ path: url.pathname, method: request.method(), body })
      assert.equal(body.expected_revision, merchant.revision)
      if (body.enabled) {
        assert.equal(body.authorize_fee, true)
        assert.equal(body.accepted_fee_basis_points, 500)
        assert.equal(body.secret_key, 'synthetic-provider-secret')
      } else assert.equal(body.authorize_fee, false)
      const { secret_key, expected_revision, authorize_fee, accepted_fee_basis_points, ...publicFields } = body
      merchant = { ...merchant, ...publicFields, revision: merchant.revision + 1, key_configured: true, fee_authorized: body.enabled }
      return send(merchant)
    }
    return send({})
  })
  const page = await context.newPage()
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  page.setDefaultTimeout(15_000)
  await page.goto(origin + '/store/git')
  await page.getByRole('heading', { name: 'Git Store', exact: true }).waitFor()
  assert.equal(await page.getByRole('link', { name: 'Git Store', exact: true }).getAttribute('href'), '/store/git')
  assert.equal(await page.getByRole('link', { name: 'Previous shop orders' }).getAttribute('href'), '/store/orders')

  await page.getByRole('button', { name: 'Buy', exact: true }).first().click()
  let dialog = page.getByRole('dialog')
  await dialog.getByLabel('Payment method', { exact: true }).selectOption('seller_epay')
  await dialog.getByRole('button', { name: 'Review total' }).click()
  await dialog.getByText(/Provider charge/).waitFor()
  assert.match(await dialog.innerText(), /0\.25/)
  assert.equal(writes.filter((value) => value.path === '/api/gitstore/orders').length, 0)
  await dialog.getByLabel('Payment method', { exact: true }).selectOption('balance')
  await dialog.getByRole('button', { name: 'Review total' }).click()
  await dialog.getByRole('button', { name: 'Confirm purchase' }).evaluate((button) => { button.click(); button.click() })
  await dialog.getByText('This request is awaiting confirmation. Check its status before continuing.').waitFor()
  await dialog.getByRole('button', { name: 'Close', exact: true }).click()
  await page.getByRole('button', { name: 'Check request status' }).click()
  dialog = page.getByRole('dialog')
  await dialog.getByText('SYNTHETIC-UNIQUE-ONE', { exact: true }).waitFor()
  assert.equal(writes.filter((value) => value.path === '/api/gitstore/orders').length, 1)
  const downloaded = page.waitForEvent('download')
  await dialog.getByRole('button', { name: 'Download file' }).click()
  assert.equal((await downloaded).suggestedFilename(), 'synthetic.txt')
  await dialog.getByRole('button', { name: 'Close', exact: true }).click()

  await page.getByRole('tab', { name: 'Redeem voucher', exact: true }).click()
  await page.getByLabel('Voucher code', { exact: true }).fill('SYNTHETIC-VOUCHER-PRIVATE')
  await page.getByRole('button', { name: 'Redeem and collect' }).evaluate((button) => { button.click(); button.click() })
  await page.getByRole('button', { name: 'Check request status' }).waitFor()
  const storage = await page.evaluate(() => JSON.stringify({ ...sessionStorage, ...localStorage }))
  assert.doesNotMatch(storage, /SYNTHETIC-VOUCHER-PRIVATE|SYNTHETIC-UNIQUE-ONE/)
  // A reload retains only the original request identity, then GET recovers it.
  await page.reload()
  await page.getByRole('button', { name: 'Check request status' }).click()
  await page.getByRole('dialog').getByText('SYNTHETIC-UNIQUE-ONE', { exact: true }).waitFor()
  assert.equal(writes.filter((value) => value.path === '/api/gitstore/redeem').length, 1)
  await page.getByRole('dialog').getByRole('button', { name: 'Close', exact: true }).click()
  await page.getByRole('tab', { name: 'My orders', exact: true }).click()
  await page.getByRole('button', { name: 'View delivery' }).first().click()
  await page.getByRole('dialog').getByText('SYNTHETIC-UNIQUE-ONE', { exact: true }).waitFor()
  await page.getByRole('dialog').getByRole('button', { name: 'Close', exact: true }).click()

  await page.getByRole('tab', { name: 'Manage products', exact: true }).click()
  await page.getByLabel('Title', { exact: true }).fill('Synthetic workflow product')
  await page.getByLabel('Delivery text', { exact: true }).fill('private delivery text')
  await page.getByRole('button', { name: 'Add delivery step' }).click()
  await page.getByLabel('Step 2', { exact: true }).selectOption('file')
  await page.getByLabel('Delivery file', { exact: true }).setInputFiles({ name: 'synthetic.txt', mimeType: 'text/plain', buffer: Buffer.from('private-file-body') })
  await page.getByRole('button', { name: 'Add delivery step' }).click()
  await page.getByLabel('Step 3', { exact: true }).selectOption('unique_stock')
  await page.getByLabel('Unique codes', { exact: true }).fill('PRIVATE-STOCK-ONE\nPRIVATE-STOCK-TWO')
  await page.getByRole('button', { name: 'Publish product', exact: true }).click()
  await page.getByText('Product published', { exact: true }).waitFor()
  const productWrites = writes.filter((value) => value.path === '/api/gitstore/products')
  assert.deepEqual(productWrites.map((value) => value.body.published), [false, true])
  assert.notEqual(productWrites[0].body.request_key, productWrites[1].body.request_key)
  await page.getByLabel('Number of vouchers', { exact: true }).fill('2')
  await page.getByRole('button', { name: 'Issue vouchers', exact: true }).click()
  await page.getByText('ISSUED-TWO', { exact: true }).waitFor()

  await page.getByLabel('Enable my payment provider', { exact: true }).check()
  await page.getByLabel('Merchant ID', { exact: true }).fill('synthetic-merchant')
  await page.getByLabel('Payment provider URL', { exact: true }).fill('https://payments.example.test')
  await page.getByLabel('Provider secret', { exact: true }).fill('synthetic-provider-secret')
  const save = page.getByRole('button', { name: 'Save payment settings', exact: true })
  assert.equal(await save.isDisabled(), true)
  await page.getByLabel(/Allow the platform to reserve the 5% fee/).check()
  await save.click()
  await page.getByText('Payment settings saved', { exact: true }).waitFor()
  assert.equal(await page.getByLabel('Provider secret', { exact: true }).inputValue(), '')
  await page.getByLabel('Enable my payment provider', { exact: true }).uncheck()
  assert.equal(await save.isDisabled(), false)
  await save.click()
  await page.getByText('Payment settings saved', { exact: true }).waitFor()
  assert.equal(writes.filter((value) => value.path === '/api/git-store/merchant/payment').length, 2)
  assert.equal(writes.filter((value) => value.path.startsWith('/api/gitstore') && JSON.stringify(value).includes('synthetic-provider-secret')).length, 0)
  assert.doesNotMatch(await page.evaluate(() => JSON.stringify({ ...sessionStorage, ...localStorage })), /PRIVATE-STOCK|private delivery text|synthetic-provider-secret/)
  await page.setViewportSize({ width: 390, height: 844 })
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1), true)
  assert.deepEqual(errors, [])
  console.log('Synthetic Git Store UI: signed quotes, single financial POST, lost-ACK recovery, vouchers, repeat collection, files, workflow publishing, and Core merchant consent passed.')
} finally {
  await browser.close()
}
