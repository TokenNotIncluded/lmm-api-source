/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
// Chromium against the isolated SSMCP build. All API responses are local fixtures.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import path from 'node:path'

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright')
const output = process.env.CHECKOUT_REVIEW_OUTPUT
assert.ok(output, 'CHECKOUT_REVIEW_OUTPUT is required')
await mkdir(output, { recursive: true })
const web = path.resolve(import.meta.dirname, '..')
const dist = path.join(web, 'dist/ssmcp-assets')
const index = await readFile(path.join(dist, 'index.html'))
assert.match(index.toString(), /\/ssmcp-assets\/static\/js\//)
const translations = JSON.parse(
  await readFile(path.join(web, 'src/i18n/locales/zh-CN.json'), 'utf8')
).translation
function t(key) {
  assert.ok(translations[key], 'Missing zh-CN translation for ' + key)
  return translations[key]
}
const report = {
  scope:
    'SSMCP isolated bundle with synthetic local CNY quote. No orders or payments submitted.',
  index_sha256: createHash('sha256').update(index).digest('hex'),
  checks: [],
  screenshots: [],
  page_errors: [],
  unexpected_requests: [],
}
const types = {
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.json': 'application/json',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.woff2': 'font/woff2',
  '.webp': 'image/webp',
}
const server = createServer(async (req, res) => {
  try {
    const pathname = new URL(req.url, 'http://127.0.0.1').pathname
    assert.equal(req.method, 'GET')
    const asset = pathname.startsWith('/ssmcp-assets/')
    const file = asset
      ? path.resolve(dist, pathname.slice('/ssmcp-assets/'.length))
      : null
    if (file) assert.ok(file.startsWith(dist + path.sep))
    else
      assert.match(
        pathname,
        /^\/(?:ssmcp|store(?:\/products\/[a-zA-Z0-9-]+)?|sign-in)\/?$/
      )
    const body = file ? await readFile(file) : index
    res.writeHead(200, {
      'content-type': file
        ? (types[path.extname(file)] ?? 'application/octet-stream')
        : 'text/html; charset=utf-8',
      'cache-control': 'no-store',
      'content-security-policy':
        "connect-src 'self'; form-action 'self'; frame-src 'none'",
    })
    res.end(body)
  } catch {
    res.writeHead(404)
    res.end()
  }
})
const now = Math.floor(Date.now() / 1000)
const user = {
  id: 1099,
  username: 'local_buyer',
  display_name: '验收买家',
  email: 'buyer@example.test',
  role: 1,
  status: 1,
  group: 'default',
  language: 'zh-CN',
  wallet_unit: 'core_credit',
  financial_projection_available: true,
  quota: 25000000,
  wallet_spendable_quota: 25000000,
  wallet_reserved_quota: 0,
  wallet_debt: 0,
}
const bundle = {
  user,
  access_token: 'synthetic-checkout-review',
  token_type: 'Bearer',
  access_expires_at: now + 86400,
  session: {
    sid: 'checkout-fixture',
    current: true,
    login_method: 'password',
    ip: '127.0.0.1',
    user_agent: 'synthetic-browser',
    created_at: now,
    last_active_at: now,
    expires_at: now + 86400,
  },
}
const wallet = {
  id: 'wallet-topup',
  record_kind: 'wallet_topup',
  title: '站内余额充值',
  description: '',
  official: true,
  status: 'published',
  payment_methods: [],
}
const traffic = {
  id: 'ssmcp-traffic-pack',
  title: 'SSMCP 流量包',
  description: '每份含 1 GiB SSMCP 中继流量。',
  seller_id: 9,
  official: true,
  status: 'published',
  visibility: 'public',
  pickup_login_required: true,
  pickup_code_required: false,
  email_pickup_link: false,
  purchase_login_required: true,
  price_quota: 500000,
  price_min_quota: 500000,
  price_max_quota: 500000,
  available_stock: 100,
  payment_methods: ['balance', 'platform:waffo_pancake'],
  variants: [
    {
      id: 'traffic-1g',
      product_id: 'ssmcp-traffic-pack',
      name: '1 GiB',
      enabled: true,
      price_quota: 500000,
      sale_available: 100,
      inventory_available: 100,
      unlimited_supply: false,
    },
  ],
}
const channel = {
  id: 'test-cny',
  provider: 'epay',
  environment: 'test',
  currency: 'CNY',
  payment_type: 'alipay',
  min_amount_minor: '100',
}
const products = [wallet, traffic]
// A capped merchant listing can have an unlimited variant. The restricted
// catalogue accepts wallet funds and requires the buyer to review its terms.
const balancePack = {
  ...traffic,
  official: false,
  record_kind: 'legacy',
  sale_limit: 500,
  paid_quantity: 2,
  sale_available: 498,
  reserved_quantity: 0,
  available_stock: -1,
  unlimited_supply: true,
  default_variant_id: traffic.variants[0].id,
  variants: [
    {
      ...traffic.variants[0],
      unlimited_supply: true,
      inventory_available: -1,
      sale_available: -1,
    },
  ],
  payment_methods: ['balance'],
}

const shop = '/api/ssmcp/store'
const payments = '/api/user/payments'
const productPath = (product) => '/store/products/' + product.id

await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
const origin = 'http://127.0.0.1:' + server.address().port
async function fixtures(context, state) {
  await context.addCookies([
    { name: 'lmm_ui_locale', value: 'zh-CN', url: origin },
    { name: 'vite-ui-theme', value: state.theme, url: origin },
  ])
  await context.addInitScript(() => localStorage.setItem('i18nextLng', 'zh-CN'))
  await context.route('**/*', async (route) => {
    const req = route.request()
    const url = new URL(req.url())
    const p = url.pathname
    const method = req.method()
    const ok = (data) =>
      route.fulfill({ json: { success: true, message: '', data } })
    if (url.origin !== origin) return route.abort('blockedbyclient')
    if (method === 'GET' && p === '/.well-known/oauth-protected-resource/mcp') {
      return route.fulfill({
        json: { resource: origin + '/mcp', authorization_servers: [origin] },
      })
    }
    if (method === 'GET' && !p.startsWith('/api/') && !p.startsWith('/core/'))
      return route.continue()
    state.requests.push(method + ' ' + p)
    if (method === 'POST' && p === '/api/user/auth/refresh') {
      return state.member
        ? ok(bundle)
        : route.fulfill({ status: 401, json: { success: false } })
    }
    if (
      method === 'POST' &&
      p === payments + '/quote' &&
      state.member &&
      state.allowQuote
    ) {
      state.allowQuote = false
      const body = req.postDataJSON()
      state.quotes.push(body)
      return ok({
        ...body,
        order_id: 'top_1001',
        account_id: String(user.id),
        provider: channel.provider,
        environment: 'test',
        credit_units: '750000',
        credit_unit: 'credit_500k_usd',
      })
    }
    if (method === 'GET') {
      if (p === '/api/status')
        return ok({
          system_name: 'LMM',
          version: 'fixture',
          quota_per_unit: 500000,
          currency_unit: 'credit',
          credits_per_usd: 500000,
          credits_per_usd_exact: '500000',
          credit_unit_schema_version: 2,
          quota_unit: 'LEDGER_QUOTA',
          ledger_quota_per_usd: '500000',
          ledger_quota_per_usd_exact: '500000',
          public_credit_unit: 'CREDIT',
          public_credits_per_usd: '500000',
          public_credits_per_usd_exact: '500000',
          ...(state.withoutFx ? {} : { cny_per_usd: '6.67' }),
          quota_display_type: 'CNY',
          password_login_enabled: true,
          register_enabled: false,
          assistant: { enabled: false },
          announcements_enabled: false,
        })
      if (p === '/api/setup') return ok({ status: true })
      if (p === '/api/site/navigation') return ok({ value: '{}', revision: 1 })
      if (p === '/api/notice') return ok('')
      if (p === shop + '/products')
        return ok({
          items: state.balanceOnly ? [wallet, balancePack] : products,
          offset: 0,
          limit: 24,
          has_more: false,
          total: 2,
        })
      const product = products.find(
        (item) => p === shop + '/products/' + item.id
      )
      if (product)
        return ok(
          state.balanceOnly && product === traffic ? balancePack : product
        )
      if (state.member) {
        if (p === '/api/user/self') return ok(user)
        if (p === '/api/ssmcp/traffic')
          return ok({
            free_remaining_bytes: 1024 ** 3,
            paid_remaining_bytes: 0,
          })
        if (
          state.balanceOnly &&
          p === shop + '/products/' + traffic.id + '/terms'
        ) {
          return ok({
            version: 'fee2e0df-7872-4329-8546-7b800cce00ac',
            content: '每份含 1 GiB 中继流量。',
            required: true,
            configured: true,
            accepted: false,
            updated_at: now,
          })
        }
        if (state.balanceOnly && p === shop + '/config')
          return ok({
            store_catalogue_supported: true,
            store_access_supported: false,
            store_terms_supported: true,
            store_checkout_recovery_supported: true,
            store_pickup_mail_supported: false,
            product_purchase_limits_supported: true,
            credits_per_usd: 500000,
          })
        if (p === shop + '/config')
          return ok({
            fee_bps: 0,
            promotion_quota: 0,
            platform_payment_methods: ['platform:waffo_pancake'],
          })
        if (p === shop + '/disclaimer')
          return ok({
            version: 'merchant-store-v1',
            accepted: !state.firstPurchase,
          })
        if (p === payments + '/channels') {
          if (state.mode === 'failure')
            return route.fulfill({ status: 502, json: { success: false } })
          if (state.mode === 'empty')
            return ok({ available: false, channels: [] })
          return ok({
            available: true,
            channels: [
              { ...channel, id: 'internal', payment_type: 'balance' },
              channel,
            ],
          })
        }
      }
    }
    report.unexpected_requests.push({ name: state.name, method, path: p })
    return route.fulfill({ status: 404, json: { success: false } })
  })
}

async function capture(page, name) {
  await page.evaluate(() => document.fonts.ready)
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - window.innerWidth
  )
  const file = name + '.png'
  await page.screenshot({
    path: path.join(output, file),
    animations: 'disabled',
  })
  report.screenshots.push(file)
  assert.ok(overflow <= 1, name + ' horizontal overflow ' + overflow)
}
async function review(browser, width, member) {
  const name = width + (member ? '-member' : '-guest')
  const theme = width === 320 ? 'light' : 'dark'
  const context = await browser.newContext({
    viewport: { width, height: width === 320 ? 720 : 844 },
    isMobile: true,
    hasTouch: true,
    locale: 'zh-CN',
    colorScheme: theme,
    reducedMotion: 'reduce',
    serviceWorkers: 'block',
  })
  const state = {
    name,
    member,
    theme,
    requests: [],
    quotes: [],
    mode: 'empty',
    allowQuote: false,
  }
  const page = await context.newPage()
  page.setDefaultTimeout(10000)
  page.on('pageerror', (error) =>
    report.page_errors.push({
      name,
      error: error instanceof Error ? error.stack : String(error),
    })
  )
  const go = (p) => page.goto(origin + p, { waitUntil: 'domcontentloaded' })
  const button = (key) =>
    page.getByRole('button', { name: t(key), exact: true })
  const link = (product) =>
    page
      .locator('#mainland-store article')
      .filter({
        has: page.getByRole('heading', { name: product.title, exact: true }),
      })
      .getByRole('link')
  try {
    await fixtures(context, state)
    await go('/ssmcp')
    if (member)
      await page.locator('#mainland-store a[href="/store/orders"]').waitFor()
    for (const product of products) {
      const target = productPath(product)
      const entry = link(product)
      await entry.waitFor()
      const href = new URL(await entry.getAttribute('href'), origin)
      assert.equal(href.origin, origin)
      assert.equal(href.pathname, member ? target : '/sign-in')
      if (!member) assert.equal(href.searchParams.get('redirect'), target)
      const caption = member
        ? product === wallet
          ? '选择金额'
          : t('Buy now')
        : t('Sign in to buy')
      assert.ok((await entry.innerText()).includes(caption))
      await entry.tap({ trial: true })
      const box = await entry.boundingBox()
      assert.ok(
        box &&
          box.x >= -1 &&
          box.x + box.width <= width + 1 &&
          box.height >= 36,
        'Unusable link for ' + product.id
      )
    }
    const trafficCard = page
      .locator('#mainland-store article')
      .filter({ hasText: traffic.title })
    await trafficCard.getByText('6.67 CNY', { exact: true }).waitFor()
    await capture(page, name + '-catalogue')
    if (!member) {
      if (width === 390) {
        // A fresh response missing the FX rate must not reuse the old CNY price.
        state.withoutFx = true
        await go('/store')
        await trafficCard
          .getByText('500,000 ' + t('credits'), { exact: true })
          .waitFor()
        assert.doesNotMatch(await trafficCard.innerText(), /CNY/)
        await capture(page, name + '-no-fx')
      }
      const selected = width === 320 ? wallet : traffic
      await link(selected).tap()
      await page.waitForURL(
        (url) =>
          url.pathname === '/sign-in' &&
          url.searchParams.get('redirect') === productPath(selected)
      )
      assert.equal(
        state.requests.some((item) => item.includes(payments)),
        false
      )
    } else {
      await link(traffic).tap()
      await page.waitForURL(origin + productPath(traffic))
      const method = (option) =>
        page.locator('input[name="store-payment"][value="' + option + '"]')
      await method('balance').waitFor()
      assert.equal(await method('balance').isChecked(), true)
      const checkout = page.locator('main aside')
      const total = checkout.locator('strong').filter({ hasText: 'CNY' })
      await checkout
        .locator('label')
        .filter({ hasText: '1 GiB' })
        .getByText('6.67 CNY', { exact: true })
        .waitFor()
      await total.waitFor()
      assert.equal(await total.innerText(), '6.67 CNY')
      await button('Increase quantity').tap()
      assert.equal(await total.innerText(), '13.34 CNY')
      await button('Decrease quantity').tap()
      assert.equal(await total.innerText(), '6.67 CNY')
      await method('platform:waffo_pancake').check()
      assert.equal(await method('platform:waffo_pancake').isChecked(), true)
      // Trial checks wait for an enabled, unobscured button without placing an order.
      await button('Place order').tap({ trial: true })
      await method('balance').check()
      await button('Place order').tap({ trial: true })
      await capture(page, name + '-traffic')
      await go('/store')
      await page.locator('#mainland-store a[href="/store/orders"]').waitFor()
      await link(wallet).tap()
      await page.waitForURL(origin + productPath(wallet))
      const panel = page.locator(
        'section[aria-labelledby="native-checkout-title"]'
      )
      await panel
        .getByText(t('No payment channel is available right now.'), {
          exact: true,
        })
        .waitFor()
      assert.equal(await page.locator('main a[href="/store"]').count(), 1)
      await panel.scrollIntoViewIfNeeded()
      await capture(page, name + '-no-channel')
      state.mode = 'failure'
      await panel.getByRole('button', { name: t('Refresh'), exact: true }).tap()
      await panel
        .getByText(t('Unable to load payment methods'), { exact: true })
        .waitFor()
      state.mode = 'ready'
      await panel.getByRole('button', { name: t('Retry'), exact: true }).tap()
      const select = panel.locator('#native-payment-channel')
      await select.waitFor()
      assert.equal(await select.inputValue(), channel.id)
      assert.equal(await select.locator('option').count(), 1)
      assert.match(await select.innerText(), /CNY/)
      const amount = panel.locator('#native-payment-amount')
      await amount.fill('0.50')
      assert.equal(await button('Review payment').isDisabled(), true)
      await amount.fill('10.25')
      state.allowQuote = true
      await button('Review payment').tap()
      await button('Confirm payment').tap({ trial: true })
      assert.equal(state.quotes.length, 1)
      const quote = state.quotes[0]
      assert.equal(quote.amount_minor, '1025')
      assert.equal(quote.currency, 'CNY')
      assert.equal(quote.channel_id, channel.id)
      assert.ok(quote.request_key)
      assert.match(await panel.innerText(), /CNY\s*10\.25/)
      await capture(page, name + '-quote')
      state.firstPurchase = width === 320
      state.balanceOnly = true
      await go('/store')
      await trafficCard
        .getByText(t('Pay with balance'), { exact: true })
        .waitFor()
      await link(traffic).tap()
      await method('balance').waitFor()
      assert.equal(await method('balance').isChecked(), true)
      assert.equal(await page.locator('input[name="store-payment"]').count(), 1)
      assert.equal(await total.innerText(), '6.67 CNY')
      await button('Place order').tap()
      const terms = page.getByRole('dialog')
      await terms
        .getByText('每份含 1 GiB 中继流量。', { exact: true })
        .waitFor()
      const confirmation = button('Agree and place order')
      assert.ok(await confirmation.isDisabled())
      const disclaimer = terms
        .locator('div[tabindex="0"]')
        .filter({ hasText: t('Store purchase disclaimer v1').slice(0, 12) })
        .last()
      await disclaimer.waitFor()
      const platform = terms.locator('#store-platform-disclaimer-accepted')
      if (state.firstPurchase) {
        await platform.waitFor()
        const needsScroll = await disclaimer.evaluate(
          (el) => el.scrollHeight > el.clientHeight + 8
        )
        if (needsScroll) {
          assert.ok(await platform.isDisabled())
          await disclaimer.focus()
          await page.keyboard.press('End')
        }
        await platform.tap()
        assert.equal(await confirmation.isDisabled(), true)
      } else {
        assert.equal(await platform.count(), 0)
      }
      await terms.locator('#store-accept-seller-terms').tap()
      await confirmation.tap({ trial: true })
      assert.equal(
        state.requests.some((r) => r === 'POST ' + shop + '/orders'),
        false
      )
      await capture(page, name + '-balance-only')
    }
    report.checks.push({ name, passed: true, requests: state.requests })
  } catch (error) {
    report.checks.push({
      name,
      passed: false,
      error: error instanceof Error ? error.stack : String(error),
      requests: state.requests,
    })
    await capture(page, name + '-failure').catch(() => {})
  } finally {
    await context.close()
    console.log(JSON.stringify(report.checks.at(-1)))
  }
}
let browser
try {
  browser = await chromium.launch({
    headless: true,
    ...(process.env.PLAYWRIGHT_CHROME_EXECUTABLE
      ? { executablePath: process.env.PLAYWRIGHT_CHROME_EXECUTABLE }
      : {}),
    args: ['--disable-dev-shm-usage'],
  })
  report.browser = browser.version()
  for (const width of [320, 390]) {
    for (const member of [false, true]) await review(browser, width, member)
  }
} finally {
  await browser?.close()
  server.close()
  await writeFile(
    path.join(output, 'report.json'),
    JSON.stringify(report, null, 2) + '\n'
  )
}
assert.deepEqual(report.unexpected_requests, [])
assert.deepEqual(report.page_errors, [])
assert.equal(report.checks.filter((check) => check.passed).length, 4)
