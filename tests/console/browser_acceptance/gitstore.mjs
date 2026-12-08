// SPDX-License-Identifier: AGPL-3.0-or-later
// Runs against the SQLx fixture's real Core RPC, Go HTTP service and built Web.
// Authentication is the actual login form. Core RPC and Go responses are real.
// The optional EPay event is explicitly signed by a disposable synthetic provider.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdir, readFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'

async function jsonResponse(response, statuses = [200]) {
  assert.ok(statuses.includes(response.status()), `${new URL(response.url()).pathname}: ${response.status()}`)
  const value = await response.json()
  assert.equal(value.success, true)
  assert.ok(value.data)
  return value.data
}
function businessResponse(page, path, method = 'POST', predicate = () => true) {
  return page.waitForResponse((response) => new URL(response.url()).pathname === path && response.request().method() === method && predicate(response.request()))
}
function codePart(order) {
  const parts = order.parts.filter((part) => part.type === 'unique_stock')
  assert.equal(parts.length, 1)
  return parts[0].text
}
async function capture(page, name) {
  const destination = join(dirname(process.env.BROWSER_RECEIPT), 'gitstore')
  await mkdir(destination, { recursive: true })
  const file = join(destination, name + '.png')
  await page.screenshot({ path: file, fullPage: true })
  return file
}
async function captureResponsive(page, name) {
  const original = page.viewportSize()
  const files = []
  try {
    for (const [width, height, suffix] of [[1280, 900, 'desktop'], [390, 844, 'mobile']]) {
      await page.setViewportSize({ width, height })
      files.push(await capture(page, `${name}-${suffix}`))
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), true, `${name}-${suffix} must fit its viewport`)
      const navigation = page.getByRole('tablist', { name: 'Git Store', exact: true })
      if (await navigation.count()) {
        const layout = await navigation.getByRole('tab', { selected: true }).evaluate((tab) => {
          const list = tab.closest('[role="tablist"]').getBoundingClientRect()
          const selected = tab.getBoundingClientRect()
          const panel = document.getElementById(tab.getAttribute('aria-controls')).getBoundingClientRect()
          return { top: list.top, bottom: list.bottom, selectedTop: selected.top, selectedBottom: selected.bottom, panelTop: panel.top }
        })
        assert.ok(layout.selectedTop >= layout.top - 1 && layout.selectedBottom <= layout.bottom + 1, `${name}-${suffix} active tab must stay inside its navigation row`)
        assert.ok(layout.panelTop >= layout.bottom + 16, `${name}-${suffix} panel must leave space below its navigation`)
      }
      const publicKey = page.getByRole('textbox', { name: 'age public key', exact: true })
      if (await publicKey.count()) {
        assert.equal(await publicKey.evaluate((field) => field.scrollWidth <= field.clientWidth + 1 && field.scrollHeight <= field.clientHeight + 1), true, `${name}-${suffix} public key must be fully visible without internal scrolling`)
      }
      const dialogs = await page.getByRole('dialog').evaluateAll((elements) => elements.map((element) => {
        const bounds = element.getBoundingClientRect()
        return { left: bounds.left, right: bounds.right, scrollWidth: element.scrollWidth, clientWidth: element.clientWidth, scrollLeft: element.scrollLeft }
      }))
      for (const dialog of dialogs) {
        assert.ok(dialog.left >= -1 && dialog.right <= width + 1, `${name}-${suffix} dialog must remain inside the viewport`)
        assert.ok(dialog.scrollWidth <= dialog.clientWidth + 1, `${name}-${suffix} dialog content must wrap without horizontal overflow`)
        assert.ok(Math.abs(dialog.scrollLeft) <= 1, `${name}-${suffix} dialog must not scroll horizontally`)
      }
    }
  } finally {
    if (original) await page.setViewportSize(original)
  }
  return files
}
async function checkDownloadedFile(page, expected) {
  const event = page.waitForEvent('download')
  await page.getByRole('dialog').getByRole('button', { name: 'Download file', exact: true }).click()
  const download = await event
  assert.equal(await download.failure(), null)
  const content = await readFile(await download.path())
  assert.deepEqual(content, expected)
  return createHash('sha256').update(content).digest('hex')
}

// This signer belongs only to the disposable test provider. Core still verifies
// the original signed form through its production EPay verification path.
function syntheticEpaySignature(fields, key) {
  const canonical = Object.entries(fields)
    .filter(([name, value]) => name !== 'sign' && name !== 'sign_type' && value !== '')
    .sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0)
    .map(([name, value]) => `${name}=${value}`).join('&')
  return createHash('md5').update(canonical + key, 'utf8').digest('hex')
}
async function syntheticProviderNotification(web, fields) {
  const destination = new URL('/api/git-store/payment/epay/notify', web)
  assert.equal(destination.hostname, '127.0.0.1')
  const response = await fetch(destination, {
    method: 'POST', redirect: 'error',
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams(fields),
  })
  assert.equal(response.status, 200, 'synthetic provider notification must reach Core verification')
  assert.equal(await response.text(), 'success')
}

export async function runGitStoreBrowser(browser, session, request, web, scenario) {
  const { seller, buyer, platform_user_id, price_credits, fee_basis_points, nonce, epay } = scenario
  assert.equal(price_credits, 200)
  assert.equal(fee_basis_points, 500)
  assert.notEqual(seller.user_id, buyer.user_id)
  assert.notEqual(platform_user_id, seller.user_id)
  assert.notEqual(platform_user_id, buyer.user_id)
  const title = 'Git Store acceptance ' + nonce
  const text = 'Private text delivery ' + nonce
  const file = Buffer.from('Private file delivery ' + nonce + '\n完整文件内容\n', 'utf8')
  const stock = ['voucher-' + nonce, 'balance-' + nonce, 'spare-' + nonce]
  if (epay) {
    assert.equal(epay.endpoint, 'https://epay.example.test')
    assert.equal(epay.merchant_id, 'browser-fixture')
    assert.ok(epay.secret_key === 'synthetic-browser-epay-key-only-in-disposable-test', 'Only a disposable synthetic provider key is allowed')
    assert.equal(epay.currency, 'CNY')
    assert.equal(epay.credits_per_minor, 10)
  }
  const errors = []
  const contexts = []
  let buyerPosts = 0
  let voucherPosts = 0
  const screenshots = []
  try {
    const merchant = await session(browser, seller.username, '/store/git')
    contexts.push(merchant.page.context())
    const sellerPage = merchant.page
    sellerPage.on('pageerror', (error) => errors.push(error.message))
    assert.equal(merchant.user, seller.user_id)
    const self = await request(sellerPage, merchant.identity, '/api/user/self')
    assert.match(self.json.data.age_public_key, /^age1[0-9a-z]+$/)
    assert.equal(Object.hasOwn(self.json.data, 'age_private_key'), false)
    const capabilities = await request(sellerPage, merchant.identity, '/api/gitstore/config')
    assert.equal(capabilities.json.data.payments_available, true)
    assert.ok(capabilities.json.data.payment_methods.some((method) => method.id === 'balance'))
    for (const step of ['text', 'file', 'unique_stock']) assert.ok(capabilities.json.data.workflow_steps.includes(step))

    await sellerPage.getByRole('tab', { name: 'Manage products', exact: true }).click()
    let sellerPaymentMethod
    let merchantConfigurationPuts = 0
    if (epay) {
      sellerPage.on('request', (request) => {
        if (request.method() === 'PUT' && new URL(request.url()).pathname === '/api/git-store/merchant/payment') merchantConfigurationPuts++
      })
      await sellerPage.getByLabel('Enable my payment provider', { exact: true }).check()
      await sellerPage.getByLabel('Merchant ID', { exact: true }).fill(epay.merchant_id)
      await sellerPage.getByLabel('Payment provider URL', { exact: true }).fill(epay.endpoint)
      await sellerPage.getByLabel('Payment method', { exact: true }).selectOption(epay.payment_type)
      await sellerPage.getByLabel('Provider secret', { exact: true }).fill(epay.secret_key)
      await sellerPage.getByLabel('Credits per CNY 0.01', { exact: true }).fill(String(epay.credits_per_minor))
      await sellerPage.getByLabel('Maximum order amount (credits)', { exact: true }).fill(String(epay.max_order_credits))
      const feeConsent = sellerPage.getByRole('checkbox', { name: `Allow the platform to reserve the 5% fee from my balance for orders up to ${epay.max_order_credits} credits.`, exact: true })
      assert.equal(await feeConsent.isChecked(), false)
      const saveSettings = sellerPage.getByRole('button', { name: 'Save payment settings', exact: true })
      assert.equal(await saveSettings.isDisabled(), true)
      await feeConsent.check()
      const configured = businessResponse(sellerPage, '/api/git-store/merchant/payment', 'PUT')
      await saveSettings.click()
      const savedSettings = await jsonResponse(await configured)
      assert.equal(savedSettings.enabled, true)
      assert.equal(savedSettings.key_configured, true)
      assert.equal(savedSettings.fee_authorized, true)
      assert.equal(savedSettings.fee_basis_points, fee_basis_points)
      assert.equal(Object.hasOwn(savedSettings, 'secret_key'), false)
      assert.equal(JSON.stringify(savedSettings).includes(epay.secret_key), false)
      await sellerPage.getByText('Payment settings saved', { exact: true }).waitFor()
      assert.equal(await sellerPage.getByLabel('Provider secret', { exact: true }).inputValue(), '')
      assert.equal(merchantConfigurationPuts, 1)
      const currentSettings = await request(sellerPage, merchant.identity, '/api/git-store/merchant/payment')
      assert.equal(currentSettings.json.data.key_configured, true)
      assert.equal(JSON.stringify(currentSettings.json).includes(epay.secret_key), false)
      const enabled = await request(sellerPage, merchant.identity, '/api/gitstore/config')
      sellerPaymentMethod = enabled.json.data.payment_methods.find((method) => method.id === 'seller_epay')
      assert.ok(sellerPaymentMethod)
      assert.equal(sellerPaymentMethod.kind, 'seller')
      await sellerPage.getByRole('group', { name: 'Payment methods', exact: true }).getByRole('checkbox', { name: 'Seller payment provider', exact: true }).check()
    }
    await sellerPage.getByLabel('Title', { exact: true }).fill(title)
    await sellerPage.getByLabel('Price (whole credits)', { exact: true }).fill(String(price_credits))
    await sellerPage.getByLabel('Description', { exact: true }).fill('Real Core, Git, file and finite-stock acceptance.')
    await sellerPage.getByLabel('Delivery text', { exact: true }).fill(text)
    await sellerPage.getByRole('button', { name: 'Add delivery step', exact: true }).click()
    await sellerPage.getByLabel('Step 2', { exact: true }).selectOption('file')
    await sellerPage.getByLabel('Delivery file', { exact: true }).setInputFiles({ name: 'gitstore-acceptance.txt', mimeType: 'text/plain', buffer: file })
    await sellerPage.getByRole('button', { name: 'Add delivery step', exact: true }).click()
    await sellerPage.getByLabel('Step 3', { exact: true }).selectOption('unique_stock')
    await sellerPage.getByLabel('Unique codes', { exact: true }).fill(stock.join('\n'))
    screenshots.push(...await captureResponsive(sellerPage, 'merchant-editor'))
    const publication = businessResponse(sellerPage, '/api/gitstore/products', 'POST', (request) => request.postDataJSON().published === true)
    await sellerPage.getByRole('button', { name: 'Publish product', exact: true }).click()
    const product = await jsonResponse(await publication, [200, 201])
    assert.match(product.id, /^[0-9a-f]{64}$/)
    assert.equal(product.owner_id, seller.user_id)
    assert.equal(product.published, true)
    assert.equal(product.kind, 'workflow')
    assert.deepEqual(product.price, { amount: price_credits, unit: 'credits' })
    assert.deepEqual([...product.payment_methods].sort(), epay ? ['balance', 'seller_epay'] : ['balance'])
    const published = await request(sellerPage, merchant.identity, `/api/gitstore/products/${product.id}`)
    const { available, ...persistedProduct } = published.json.data
    assert.deepEqual(persistedProduct, product)
    assert.equal(available, stock.length)
    await sellerPage.getByText('Product published', { exact: true }).waitFor()
    assert.equal(await sellerPage.getByLabel('Title', { exact: true }).isVisible(), false, 'Publishing must return to product management')
    const editorToggle = sellerPage.getByRole('button', { name: 'Publish a product', exact: true })
    await editorToggle.click()
    await sellerPage.getByLabel('Title', { exact: true }).fill('Unpublished draft ' + nonce)
    await editorToggle.click()
    assert.equal(await sellerPage.getByLabel('Title', { exact: true }).isVisible(), false)
    await editorToggle.click()
    assert.equal(await sellerPage.getByLabel('Title', { exact: true }).inputValue(), 'Unpublished draft ' + nonce, 'Collapsing the editor must preserve the draft')
    await editorToggle.click()
    await sellerPage.getByLabel('Product', { exact: true }).selectOption(product.id)
    const issued = businessResponse(sellerPage, `/api/gitstore/products/${product.id}/vouchers`)
    await sellerPage.getByRole('button', { name: 'Issue vouchers', exact: true }).click()
    const batch = await jsonResponse(await issued, [200, 201])
    assert.equal(batch.vouchers.length, 1)
    const voucher = batch.vouchers[0].code
    assert.ok(voucher)

    const customer = await session(browser, buyer.username, '/store/git')
    contexts.push(customer.page.context())
    const page = customer.page
    page.on('pageerror', (error) => errors.push(error.message))
    page.on('request', (request) => {
      const path = new URL(request.url()).pathname
      if (request.method() === 'POST' && path === '/api/gitstore/orders') buyerPosts++
      if (request.method() === 'POST' && path === '/api/gitstore/redeem') voucherPosts++
    })
    assert.equal(customer.user, buyer.user_id)
    const buyerSelf = await request(page, customer.identity, '/api/user/self')
    assert.match(buyerSelf.json.data.age_public_key, /^age1[0-9a-z]+$/)
    await page.getByRole('tab', { name: 'Redeem voucher', exact: true }).click()
    await page.getByLabel('Voucher code', { exact: true }).fill(voucher)
    const redeemed = businessResponse(page, '/api/gitstore/redeem')
    await page.getByRole('button', { name: 'Redeem and collect', exact: true }).evaluate((button) => { button.click(); button.click() })
    const voucherOrder = await jsonResponse(await redeemed, [200, 201])
    assert.equal(voucherOrder.product_id, product.id)
    assert.equal(voucherOrder.buyer_id, buyer.user_id)
    assert.equal(voucherOrder.method, 'voucher')
    assert.ok(['fulfilled', 'delivered_pending_settlement'].includes(voucherOrder.state))
    assert.ok(stock.includes(codePart(voucherOrder)))
    await page.getByRole('dialog').getByText(text, { exact: true }).waitFor()
    const fileHash = await checkDownloadedFile(page, file)
    await page.getByRole('dialog').getByRole('button', { name: 'Close', exact: true }).click()
    assert.equal(voucherPosts, 1)

    await page.getByRole('tab', { name: 'Products', exact: true }).click()
    const card = page.locator('article').filter({ has: page.getByRole('heading', { name: title, exact: true }) })
    await card.getByRole('button', { name: 'Buy', exact: true }).click()
    let dialog = page.getByRole('dialog')
    await dialog.getByLabel('Payment method', { exact: true }).selectOption('balance')
    const quoted = businessResponse(page, `/api/gitstore/products/${product.id}/quote`, 'GET')
    await dialog.getByRole('button', { name: 'Review total', exact: true }).click()
    const quote = await jsonResponse(await quoted)
    assert.deepEqual(quote.total, { amount: price_credits, unit: 'credits' })
    assert.deepEqual(quote.fee, { amount: 10, unit: 'credits' })
    assert.deepEqual(quote.seller_net, { amount: 190, unit: 'credits' })
    assert.equal(buyerPosts, 0)
    screenshots.push(...await captureResponsive(page, 'checkout'))
    const purchased = businessResponse(page, '/api/gitstore/orders')
    await dialog.getByRole('button', { name: 'Confirm purchase', exact: true }).evaluate((button) => { button.click(); button.click() })
    let paidOrder = await jsonResponse(await purchased, [200, 201, 202])
    assert.equal(paidOrder.product_id, product.id)
    assert.equal(paidOrder.buyer_id, buyer.user_id)
    assert.equal(paidOrder.payment_method, 'balance')
    // A pending result is reconciled only by real GETs. No second order POST.
    for (let attempt = 0; attempt < 20 && paidOrder.state !== 'fulfilled'; attempt++) {
      await new Promise((resolve) => setTimeout(resolve, 250))
      paidOrder = (await request(page, customer.identity, `/api/gitstore/orders/${paidOrder.id}`)).json.data
    }
    assert.equal(paidOrder.state, 'fulfilled')
    assert.equal(paidOrder.fee_amount, 10)
    assert.equal(paidOrder.seller_amount, 190)
    assert.notEqual(codePart(paidOrder), codePart(voucherOrder))
    assert.ok(stock.includes(codePart(paidOrder)))
    dialog = page.getByRole('dialog')
    if (!await dialog.getByText(text, { exact: true }).isVisible()) await dialog.getByRole('button', { name: 'Refresh status', exact: true }).click()
    await dialog.getByText(text, { exact: true }).waitFor()
    assert.equal(await checkDownloadedFile(page, file), fileHash)
    screenshots.push(...await captureResponsive(page, 'delivery'))
    await dialog.getByRole('button', { name: 'Close', exact: true }).click()
    assert.equal(buyerPosts, 1)

    let externalOrder
    let externalProviderMinor
    let externalCallbackRepeatSuccess = false
    if (epay) {
      await card.getByRole('button', { name: 'Buy', exact: true }).click()
      dialog = page.getByRole('dialog')
      // The actual server decides whether this seller's provider is available.
      await dialog.getByLabel('Payment method', { exact: true }).selectOption('seller_epay')
      assert.equal(await dialog.getByLabel('Payment method', { exact: true }).locator('option:checked').textContent(), 'Seller payment provider')
      const externalQuoted = businessResponse(page, `/api/gitstore/products/${product.id}/quote`, 'GET')
      await dialog.getByRole('button', { name: 'Review total', exact: true }).click()
      const externalQuote = await jsonResponse(await externalQuoted)
      assert.equal(externalQuote.payment_method, 'seller_epay')
      assert.deepEqual(externalQuote.total, { amount: price_credits, unit: 'credits' })
      assert.deepEqual(externalQuote.fee, { amount: 10, unit: 'credits' })
      assert.deepEqual(externalQuote.seller_net, { amount: 190, unit: 'credits' })
      assert.equal(externalQuote.provider_currency, 'CNY')
      assert.equal(externalQuote.provider_amount_minor, 20)
      externalProviderMinor = externalQuote.provider_amount_minor
      // The real CNY charge must be visible before a financial request exists.
      await dialog.getByText(/^Provider charge:.*0[.,]20$/).waitFor()
      assert.equal(buyerPosts, 1)
      const externalPurchased = businessResponse(page, '/api/gitstore/orders')
      await dialog.getByRole('button', { name: 'Confirm purchase', exact: true }).evaluate((button) => { button.click(); button.click() })
      const pendingResponse = await externalPurchased
      assert.equal(pendingResponse.status(), 202)
      externalOrder = await jsonResponse(pendingResponse, [202])
      assert.equal(externalOrder.state, 'pending_payment')
      assert.equal(externalOrder.payment_method, 'seller_epay')
      assert.equal(externalOrder.product_id, product.id)
      assert.equal(externalOrder.buyer_id, buyer.user_id)
      assert.equal(externalOrder.parts.length, 0)
      await page.getByRole('dialog').getByText('Seller payment provider', { exact: true }).waitFor()
      const checkout = new URL(externalOrder.checkout_url)
      assert.equal(checkout.origin, epay.endpoint)
      assert.equal(checkout.pathname, '/submit.php')
      const checkoutFields = Object.fromEntries(checkout.searchParams)
      assert.equal(checkoutFields.pid, epay.merchant_id)
      assert.equal(checkoutFields.type, epay.payment_type)
      assert.equal(checkoutFields.out_trade_no, 'gitstore_' + externalOrder.id)
      assert.equal(checkoutFields.money, '0.20')
      assert.equal(checkoutFields.sign_type, 'MD5')
      assert.equal(checkoutFields.sign, syntheticEpaySignature(checkoutFields, epay.secret_key))
      assert.equal(externalOrder.checkout_url.includes(epay.secret_key), false)
      dialog = page.getByRole('dialog')
      const checkoutLink = dialog.getByRole('link', { name: 'Continue to payment', exact: true })
      await checkoutLink.waitFor()
      assert.equal(await checkoutLink.getAttribute('href'), checkout.href)
      assert.equal(buyerPosts, 2)
      const stillPending = await request(page, customer.identity, `/api/gitstore/orders/${externalOrder.id}`)
      assert.equal(stillPending.json.data.state, 'pending_payment')
      assert.equal(stillPending.json.data.parts.length, 0)
      // No public website is visited and no paid/receipt field is invented.
      // This synthetic provider posts the exact original signed notification.
      const callback = {
        pid: epay.merchant_id, type: epay.payment_type,
        out_trade_no: 'gitstore_' + externalOrder.id,
        trade_no: 'synthetic_gitstore_' + nonce,
        trade_status: 'TRADE_SUCCESS', money: '0.20', sign_type: 'MD5',
      }
      callback.sign = syntheticEpaySignature(callback, epay.secret_key)
      await syntheticProviderNotification(web, callback)
      for (let attempt = 0; attempt < 20 && externalOrder.state !== 'fulfilled'; attempt++) {
        externalOrder = (await request(page, customer.identity, `/api/gitstore/orders/${externalOrder.id}`)).json.data
        if (externalOrder.state !== 'fulfilled') await new Promise((resolve) => setTimeout(resolve, 250))
      }
      assert.equal(externalOrder.state, 'fulfilled')
      assert.equal(externalOrder.fee_amount, 10)
      assert.equal(externalOrder.seller_amount, 190)
      assert.equal(new Set([codePart(voucherOrder), codePart(paidOrder), codePart(externalOrder)]).size, 3)
      assert.ok(stock.includes(codePart(externalOrder)))
      await syntheticProviderNotification(web, callback)
      const callbackRepeat = await request(page, customer.identity, `/api/gitstore/orders/${externalOrder.id}`)
      assert.equal(callbackRepeat.json.data.state, 'fulfilled')
      assert.deepEqual(callbackRepeat.json.data.parts, externalOrder.parts)
      assert.equal(callbackRepeat.json.data.age_ciphertext, externalOrder.age_ciphertext)
      externalCallbackRepeatSuccess = true
      await dialog.getByRole('button', { name: 'Refresh status', exact: true }).click()
      await dialog.getByText(text, { exact: true }).waitFor()
      assert.equal(await checkDownloadedFile(page, file), fileHash)
      await dialog.getByRole('button', { name: 'Close', exact: true }).click()
      assert.equal(buyerPosts, 2)
      assert.equal(merchantConfigurationPuts, 1)
      for (const currentPage of [sellerPage, page]) {
        const persisted = await currentPage.evaluate(() => JSON.stringify({ ...sessionStorage, ...localStorage }))
        assert.equal(persisted.includes(epay.secret_key), false)
      }
    }

    const repeated = await request(page, customer.identity, `/api/gitstore/orders/${paidOrder.id}`)
    assert.deepEqual(repeated.json.data.parts, paidOrder.parts)
    assert.equal(repeated.json.data.age_ciphertext, paidOrder.age_ciphertext)
    const voucherAgain = await request(page, customer.identity, `/api/gitstore/orders/${voucherOrder.id}`)
    assert.deepEqual(voucherAgain.json.data.parts, voucherOrder.parts)
    // A distinct request key cannot consume the same voucher a second time.
    await page.getByRole('tab', { name: 'Redeem voucher', exact: true }).click()
    await page.getByLabel('Voucher code', { exact: true }).fill(voucher)
    const replayEvent = businessResponse(page, '/api/gitstore/redeem')
    await page.getByRole('button', { name: 'Redeem and collect', exact: true }).click()
    const replay = await replayEvent
    assert.equal(replay.status(), 409)
    assert.equal((await replay.json()).success, false)
    await page.getByRole('alert').filter({ hasText: 'Check My orders for an existing delivery, or ask the seller to check this voucher.' }).waitFor()
    assert.equal(voucherPosts, 2)
    const remaining = await request(sellerPage, merchant.identity, '/api/gitstore/products?own=true')
    const expectedRemaining = epay ? 0 : 1
    assert.equal(remaining.json.data.items.find((item) => item.id === product.id).available, expectedRemaining)
    const ownProducts = sellerPage.getByRole('region', { name: 'My products', exact: true })
    await ownProducts.getByRole('button', { name: 'Refresh stock', exact: true }).click()
    const ownedProduct = ownProducts.locator('article').filter({ has: sellerPage.getByRole('heading', { name: title, exact: true }) })
    await ownedProduct.getByText(`Remaining stock: ${expectedRemaining}`, { exact: true }).waitFor()
    let stockPosts = 0
    sellerPage.on('request', (request) => {
      if (request.method() === 'POST' && new URL(request.url()).pathname === `/api/gitstore/products/${product.id}/stock`) stockPosts++
    })
    await ownedProduct.getByRole('button', { name: 'Add stock', exact: true }).click()
    await ownedProduct.getByLabel('New unique codes', { exact: true }).fill('restock-' + nonce)
    const replenished = businessResponse(sellerPage, `/api/gitstore/products/${product.id}/stock`)
    await ownedProduct.getByRole('button', { name: 'Add stock', exact: true }).evaluate((button) => { button.click(); button.click() })
    await jsonResponse(await replenished, [200, 201])
    await ownedProduct.getByText(`Remaining stock: ${expectedRemaining + 1}`, { exact: true }).waitFor()
    assert.equal(stockPosts, 1)
    const afterRestock = await request(sellerPage, merchant.identity, `/api/gitstore/products/${product.id}`)
    assert.equal(afterRestock.json.data.available, expectedRemaining + 1)
    screenshots.push(...await captureResponsive(sellerPage, 'merchant-stock'))
    await ownedProduct.getByRole('button', { name: 'Add stock', exact: true }).click()
    await ownedProduct.getByLabel('New unique codes', { exact: true }).fill(stock[0])
    const duplicateStockEvent = businessResponse(sellerPage, `/api/gitstore/products/${product.id}/stock`)
    await ownedProduct.getByRole('button', { name: 'Add stock', exact: true }).click()
    const duplicateStock = await duplicateStockEvent
    assert.equal(duplicateStock.status(), 409)
    assert.equal((await duplicateStock.json()).success, false)
    await ownedProduct.getByRole('alert').filter({ hasText: 'Some codes may already exist. Refresh the stock and use only new codes.' }).waitFor()
    assert.equal(await ownedProduct.getByLabel('New unique codes', { exact: true }).inputValue(), stock[0])
    assert.equal(stockPosts, 2)
    const afterDuplicate = await request(sellerPage, merchant.identity, `/api/gitstore/products/${product.id}`)
    assert.equal(afterDuplicate.json.data.available, expectedRemaining + 1)
    await page.getByRole('tab', { name: 'My orders', exact: true }).click()
    await page.getByRole('button', { name: 'Refresh status', exact: true }).click()
    await page.getByRole('button', { name: 'View delivery', exact: true }).first().waitFor()
    screenshots.push(...await captureResponsive(page, 'orders'))
    assert.equal(await page.getByRole('link', { name: 'Previous shop orders', exact: true }).getAttribute('href'), '/store/orders')
    assert.doesNotMatch(await page.evaluate(() => JSON.stringify({ ...sessionStorage, ...localStorage })), /Private text delivery|voucher-[a-z0-9]|balance-[a-z0-9]|AGE-SECRET-KEY-/i)
    const profileResponse = businessResponse(page, '/api/user/self', 'GET')
    await page.goto(new URL('/profile?tab=account', web).href)
    const profile = await jsonResponse(await profileResponse)
    assert.equal(profile.id, buyer.user_id)
    assert.equal(profile.age_public_key, buyerSelf.json.data.age_public_key)
    assert.match(profile.age_public_key, /^age1[0-9a-z]+$/)
    assert.equal(Object.hasOwn(profile, 'age_private_key'), false)
    assert.doesNotMatch(JSON.stringify(profile), /AGE-SECRET-KEY-/i)
    const publicKey = page.getByLabel('age public key', { exact: true })
    await publicKey.waitFor()
    assert.equal(await publicKey.inputValue(), profile.age_public_key)
    assert.equal(await publicKey.evaluate((element) => element.readOnly), true)
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write'], { origin: new URL(web).origin })
    await page.bringToFront()
    assert.equal(await page.evaluate(() => window.isSecureContext && typeof navigator.clipboard?.readText === 'function' && typeof navigator.clipboard?.writeText === 'function'), true)
    await page.evaluate(() => navigator.clipboard.writeText(''))
    await page.getByRole('button', { name: 'Copy public key', exact: true }).click()
    await page.getByRole('status').filter({ hasText: 'Public key copied' }).waitFor()
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), profile.age_public_key)
    const publicProfile = await page.evaluate(() => ({
      text: document.body.innerText,
      inputs: [...document.querySelectorAll('input, textarea')].map((element) => element.value),
    }))
    assert.doesNotMatch(JSON.stringify(publicProfile), /AGE-SECRET-KEY-|age_private_key/i)
    assert.doesNotMatch(await page.evaluate(() => JSON.stringify({ ...sessionStorage, ...localStorage })), /AGE-SECRET-KEY-/i)
    screenshots.push(...await captureResponsive(page, 'profile-age'))
    assert.deepEqual(errors, [])
    return {
      product_id: product.id, buyer_id: buyer.user_id, seller_id: seller.user_id, platform_user_id,
      voucher_order_id: voucherOrder.id, balance_order_id: paidOrder.id,
      total: price_credits, fee_amount: paidOrder.fee_amount, seller_amount: paidOrder.seller_amount,
      redeem_repeat_status: replay.status(), delivery_repeat_equal: true, file_sha256: fileHash,
      financial_post_count: buyerPosts, voucher_post_count: voucherPosts - 1,
      rejected_repeat_post_count: 1, remaining_stock: expectedRemaining + 1, screenshots,
      restock_post_count: stockPosts, duplicate_stock_status: duplicateStock.status(),
      profile_age: { owner_id: profile.id, public_key_visible: true, clipboard_equal: true, private_key_absent: true },
      ...(epay ? { external_order_id: externalOrder.id, external_provider_minor: externalProviderMinor, external_callback_repeat_success: externalCallbackRepeatSuccess, merchant_configuration_put_count: merchantConfigurationPuts, provider_evidence: 'synthetic signed EPay provider in a disposable test; no real payment was collected' } : {}),
    }
  } finally {
    for (const context of contexts) await context.close()
  }
}
