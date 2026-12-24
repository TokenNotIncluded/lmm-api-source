/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program. If not, see <https://www.gnu.org/licenses/>.
*/
import assert from 'node:assert/strict'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright')
const reviewUrl = new URL(
  process.env.CONSOLE_REVIEW_ORIGIN ?? 'http://127.0.0.1:4174'
)
assert.equal(reviewUrl.protocol, 'http:')
assert.equal(reviewUrl.hostname, '127.0.0.1')
assert.equal(reviewUrl.username, '')
assert.equal(reviewUrl.password, '')
assert.equal(reviewUrl.pathname, '/')
assert.equal(reviewUrl.search, '')
assert.equal(reviewUrl.hash, '')
const origin = reviewUrl.origin
const output = process.env.CONSOLE_REVIEW_OUTPUT
if (!output) throw new Error('CONSOLE_REVIEW_OUTPUT is required')
await mkdir(output, { recursive: true })
const sessionsPath = '/profile?tab=security#login-sessions'
const userRoutes = [
  '/temporary-activations',
  '/',
  '/dashboard/overview',
  '/dashboard/models',
  '/dashboard/flow',
  '/keys',
  '/wallet',
  '/company',
  '/profile',
  sessionsPath,
  '/ssmcp',
  '/chat-management',
  '/drawing',
  '/usage-logs/common',
  '/usage-logs/task',
  '/open-source-bounties',
  '/tool-market',
  '/support',
  '/todos',
  '/developers',
  '/guide',
  '/pricing',
  '/status',
  '/scripts',
  '/challenges',
  '/rankings',
  '/workspace',
  '/playground',
]
const adminRoutes = [
  '/dashboard/overview',
  '/channels',
  '/models/metadata',
  '/models/deployments',
  '/users',
  '/redemption-codes',
  '/discount-codes',
  '/red-packets',
  '/subscriptions',
  '/subscriptions/reset',
  '/system-info',
  '/system-settings',
  '/operations/sources',
  '/dashboard/users',
]
for (const category of [
  'site',
  'auth',
  'billing',
  'models',
  'security',
  'content',
  'operations',
]) {
  const source = await readFile(
    new URL(
      `../src/features/system-settings/${category}/section-registry.tsx`,
      import.meta.url
    ),
    'utf8'
  )
  for (const match of source.matchAll(/\bid: '([^']+)'/g)) {
    adminRoutes.push(`/system-settings/${category}/${match[1]}`)
  }
}
const requestedRoutes = process.env.CONSOLE_REVIEW_ROUTES?.split(',')
const populatedPricing = process.env.CONSOLE_REVIEW_PRICING === 'populated'
assert.ok(!process.env.CONSOLE_REVIEW_PRICING || populatedPricing)
assert.ok(
  !populatedPricing ||
    (requestedRoutes?.length === 1 && requestedRoutes[0] === '/pricing'),
  'Populated pricing review must select only /pricing'
)
if (requestedRoutes) {
  const knownRoutes = new Set([...userRoutes, ...adminRoutes])
  assert.ok(
    requestedRoutes.length > 0 &&
      requestedRoutes.every((route) => knownRoutes.has(route)),
    'CONSOLE_REVIEW_ROUTES must select registered review routes'
  )
}
const selectRoutes = (routes) =>
  requestedRoutes
    ? routes.filter((route) => requestedRoutes.includes(route))
    : routes
const report = []
const browser = await chromium.launch({
  headless: true,
  ...(process.env.PLAYWRIGHT_CHROME_EXECUTABLE
    ? { executablePath: process.env.PLAYWRIGHT_CHROME_EXECUTABLE }
    : {}),
})

async function settle(page) {
  await page.waitForTimeout(800)
  await page.evaluate(() => document.fonts.ready)
}

async function dismissConsent(page) {
  const reject = page.getByRole('button', {
    name: /^(Do not collect|不收集|拒绝收集)$/,
  })
  if (await reject.isVisible()) await reject.click()
}

async function checkOverviewMotion(page, width) {
  const surface = width === 390 ? 'dock' : 'sidebar'
  const marker = page.locator(`[data-console-selection="${surface}"]:visible`)
  const active = async () => {
    await marker.waitFor()
    assert.equal(await marker.count(), 1)
    return marker.evaluate((node) => {
      const rect = node.getBoundingClientRect()
      return {
        x: rect.x,
        y: rect.y,
        pointer: getComputedStyle(node).pointerEvents,
      }
    })
  }
  const before = await active()
  assert.equal(before.pointer, 'none')
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  const metrics = page.locator('.overview-chart-metrics')
  const buttons = metrics.getByRole('button')
  await metrics.waitFor()
  const selected = metrics.locator('[aria-pressed=true]')
  const start = await selected.textContent()
  const offset = () =>
    metrics.evaluate((node) => getComputedStyle(node, '::before').transform)
  const initial = await offset()
  const target = metrics.locator('[aria-pressed=false]').first()
  const next = await target.textContent()
  await target.click()
  await settle(page)
  assert.equal(await selected.textContent(), next)
  assert.notEqual(await offset(), initial)
  await metrics.scrollIntoViewIfNeeded()
  await page.screenshot({
    path: path.join(output, `selected-metric-${width}.png`),
  })
  await buttons.filter({ hasText: start }).first().click()
  const links = page.locator(
    width === 390 ? '.console-mobile-dock' : '[data-slot=sidebar-content]'
  )
  for (const path of ['/keys', '/dashboard/overview']) {
    const link = links.locator(`a[href="${path}"]:visible`).first()
    await link.click()
    await page.waitForURL((url) => url.pathname === path)
    await settle(page)
    const after = await active()
    assert.equal(after.pointer, 'none')
    const distance = Math.hypot(after.x - before.x, after.y - before.y)
    assert.ok(path === '/keys' ? distance > 4 : distance < 2)
  }
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await metrics.waitFor()
  assert.equal(await offset(), 'none')
}

// The admin persona supplies two synthetic channels. Exercise draft protection
// and list controls, without submitting the editor or touching any credentials.
async function checkChannels(page, capture) {
  const workspace = page.getByRole('region', { name: /^(Configuration|配置)$/ })
  const primaryName = 'Synthetic primary provider'
  const primary = workspace.getByRole('article', { name: primaryName })
  const fallback = workspace.getByRole('article', {
    name: 'Synthetic fallback provider',
  })
  await primary.waitFor()
  await fallback.waitFor()
  const search = workspace.getByLabel(/^(Search|搜索)$/)
  const filter = workspace.getByRole('button', { name: /^(Filter|筛选)/ })
  const quickStatus = workspace.getByRole('group', { name: /^(Status|状态)$/ })
  await quickStatus.getByRole('button', { name: /^(Enabled|已启用)$/ }).click()
  await filter.click()
  const status = workspace.getByRole('combobox', { name: /^(Status|状态)$/ })
  assert.equal(await status.inputValue(), 'enabled')
  await fallback.waitFor({ state: 'hidden' })
  await primary.waitFor()
  await capture('-enabled')
  await filter.click()
  await search.fill('fallback')
  await workspace
    .getByText(/^(No results found|搜索无结果)$/)
    .first()
    .waitFor()
  assert.equal(await workspace.getByRole('article').count(), 0)
  await search.press('Escape')
  assert.equal(await search.inputValue(), '')
  await primary.waitFor()
  assert.equal(await fallback.count(), 0)
  await workspace
    .getByRole('button', { name: /^(Clear filters|清除筛选)$/ })
    .first()
    .click()
  assert.equal(await search.inputValue(), '')
  await primary.waitFor()
  await fallback.waitFor()
  if (page.viewportSize().width === 1440) {
    await workspace
      .getByRole('button', { name: /^(Card view|卡片视图)$/ })
      .click()
    await workspace.locator('[data-layout="cards"] article').first().waitFor()
    await capture('-cards')
    await workspace
      .getByRole('button', { name: /^(List view|列表视图)$/ })
      .click()
  }
  const edit = primary.locator('button[data-action="edit"]')
  await edit.click()
  const sheet = page.locator('[data-slot="sheet-content"]:visible')
  const name = sheet.getByRole('textbox', { name: /^(Name|名称)$/ })
  assert.equal(await name.inputValue(), primaryName)
  await capture('-editor')
  await name.fill('Unsaved local draft')
  const nav = sheet.getByRole('navigation')
  const routingTab = nav.getByRole('button', { name: /^(Routing|路由)$/ })
  await routingTab.click()
  const routing = sheet.getByRole('region', { name: /^(Routing|路由)$/ })
  assert.ok(await routing.evaluate((node) => node === document.activeElement))
  await capture('-routing')
  assert.equal(await routingTab.getAttribute('aria-current'), 'location')
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: /^(Stay|留下来)$/ }).click()
  assert.equal(await name.inputValue(), 'Unsaved local draft')
  await sheet.getByRole('button', { name: /^(Cancel|取消)$/ }).click()
  await page.getByRole('button', { name: /^(Leave|离开)$/ }).click()
  await sheet.waitFor({ state: 'hidden' })
  await primary.waitFor()
  await edit.click()
  assert.equal(await name.inputValue(), primaryName)
  await page.keyboard.press('Escape')
  await sheet.waitFor({ state: 'hidden' })
  await capture('-discarded')
}

async function snapshot(page, persona, destination, errors, suffix = '') {
  await settle(page)
  if (destination === '/ssmcp' || destination === sessionsPath) {
    const paintedPanels = await page
      .locator('.console-page [data-slot="card"]:visible')
      .evaluateAll(
        (nodes) =>
          nodes.filter((el) => {
            const css = getComputedStyle(el)
            return (
              css.backgroundColor !== 'rgba(0, 0, 0, 0)' ||
              css.boxShadow !== 'none' ||
              css.borderTopWidth !== '0px'
            )
          }).length
      )
    assert.equal(paintedPanels, 0, `Unexpected panel frame on ${destination}`)
  }
  const name = `${persona}${destination.replaceAll(/[/?=#]/g, '-')}-${page.viewportSize().width}${suffix}`
  const text = await page.locator('body').innerText()
  const dimensions = await page.evaluate(() => ({
    width: innerWidth,
    scroll: document.documentElement.scrollWidth,
    navigationTabs: [
      ...document.querySelectorAll(
        '[role="tablist"][data-variant="navigation"]'
      ),
    ]
      .filter((node) => node.getBoundingClientRect().width > 0)
      .map((node) => ({
        height: node.getBoundingClientRect().height,
        profileGrid:
          location.pathname === '/profile' &&
          innerWidth === 390 &&
          node.matches('.console-page-tabs > [role="tablist"]'),
        columns: new Set(
          [...node.querySelectorAll('[role="tab"]')].map((tab) =>
            Math.round(tab.getBoundingClientRect().left)
          )
        ).size,
        targets: [...node.querySelectorAll('[role="tab"]')].map((tab) => {
          const rect = tab.getBoundingClientRect()
          return Math.min(rect.width, rect.height)
        }),
        rows: new Set(
          [...node.querySelectorAll('[role="tab"]')].map((tab) =>
            Math.round(tab.getBoundingClientRect().top)
          )
        ).size,
        overflowing: node.scrollWidth > node.clientWidth,
      })),
  }))
  const title = await page.locator('h1:visible,h2:visible').allTextContents()
  const crash =
    /Oops|Internal Server Error|Something went wrong|PERSONA_DEBUG_UNMOCKED_REQUEST|Invalid language tag|invalid language tag|糟糕！出错了/.test(
      text
    )
  const loadErrors =
    text.match(
      /无法加载企业资料|待办加载失败|获取启用模型失败|加载 playground 模型失败|无法加载符合条件的订阅/g
    ) ?? []
  const errorToasts = await page
    .locator('[data-sonner-toast][data-type="error"]:visible')
    .allTextContents()
  const entry = {
    persona,
    path: destination,
    url: page.url(),
    title,
    screenshot: `${name}.png`,
    dimensions,
    crash,
    errors: [...errors, ...loadErrors, ...errorToasts],
    text: text.slice(0, 16000),
  }
  await page.screenshot({
    path: path.join(output, entry.screenshot),
    fullPage: true,
    animations: 'disabled',
  })
  report.push(entry)
  console.log(
    JSON.stringify({
      path: destination,
      width: dimensions.width,
      suffix,
      title,
      crash,
      errors: errors.slice(0, 3),
    })
  )
  await writeFile(
    path.join(output, 'report.json'),
    JSON.stringify(report, null, 2)
  )
}

try {
  for (const [persona, routes, width] of [
    ['l1', selectRoutes(userRoutes), 1440],
    ['admin', selectRoutes(adminRoutes), 1440],
    ['l1', selectRoutes(userRoutes), 390],
    ['admin', selectRoutes(adminRoutes), 390],
  ]) {
    if (
      process.env.CONSOLE_REVIEW_WIDTH &&
      Number(process.env.CONSOLE_REVIEW_WIDTH) !== width
    ) {
      continue
    }
    if (routes.length === 0) continue
    const context = await browser.newContext({
      viewport: { width, height: width === 390 ? 844 : 1000 },
      hasTouch: width === 390,
      reducedMotion: 'reduce',
      locale: 'zh-CN',
      serviceWorkers: 'block',
    })
    await context.addCookies([
      { name: 'vite-ui-theme', value: 'light', url: origin },
    ])
    await context.addInitScript(() => {
      localStorage.setItem('i18nextLng', 'zh-CN')
      localStorage.setItem('lmm:source-consent:v2', 'no')
    })
    const errors = []
    await context.route('**/*', async (route) => {
      const url = new URL(route.request().url())
      if (url.origin !== origin) return route.abort('blockedbyclient')
      if (url.pathname === '/.well-known/oauth-authorization-server') {
        return route.fulfill({
          json: {
            issuer: origin,
            authorization_endpoint: `${origin}/api/oauth2/authorize`,
            lmm_client_ids_supported: ['lmm-pi'],
            scopes_supported: ['profile'],
            lmm_isolated_loopback_test: true,
          },
        })
      }
      if (url.pathname === '/.well-known/oauth-protected-resource/api/oauth2') {
        return route.fulfill({
          json: {
            resource: `${origin}/api/oauth2`,
            authorization_servers: [origin],
          },
        })
      }
      if (url.pathname === '/.well-known/oauth-protected-resource/mcp') {
        return route.fulfill({
          json: { resource: `${origin}/mcp`, authorization_servers: [origin] },
        })
      }
      if (url.pathname === '/api/status') {
        return route.fulfill({
          json: {
            success: true,
            data: {
              system_name: 'LMM Best',
              logo: '/logo.png',
              assistant: { enabled: true },
              announcements_enabled: false,
            },
          },
        })
      }
      if (
        url.pathname.startsWith('/api/') ||
        url.pathname.startsWith('/core/')
      ) {
        errors.push(`NETWORK: ${route.request().method()} ${url.pathname}`)
        return route.abort('blockedbyclient')
      }
      return route.continue()
    })
    const page = await context.newPage()
    page.setDefaultTimeout(10000)
    page.on('pageerror', (error) => errors.push(String(error.stack ?? error)))
    page.on('console', (message) => {
      if (message.type() === 'error') {
        const resource = message.location().url
        errors.push(
          resource
            ? `${message.text()} ${new URL(resource, origin).pathname}`
            : message.text()
        )
      }
    })
    const initial = new URL(routes[0], origin)
    initial.searchParams.set('debug_persona', persona)
    initial.searchParams.set('console_review', '1')
    if (populatedPricing) {
      initial.searchParams.set('pricing_review', 'populated')
    }
    await page.goto(initial.href, {
      waitUntil: 'domcontentloaded',
      timeout: 30_000,
    })
    // Cold development bundles can need more time to load the debug entry.
    // Route/error/unknown-request assertions below remain unchanged.
    await page.getByTestId('persona-debug-trigger').waitFor({ timeout: 30_000 })
    await settle(page)
    await dismissConsent(page)
    for (const destination of routes) {
      errors.length = 0
      try {
        await page.evaluate((to) => {
          history.pushState({}, '', to)
          window.dispatchEvent(new PopStateEvent('popstate'))
        }, destination)
        await settle(page)
        if (destination === '/dashboard/overview' && persona === 'l1') {
          await checkOverviewMotion(page, width)
          const support = page.locator(
            '.overview-quick-actions a[href="/support"]'
          )
          await support.waitFor({ state: 'visible' })
          assert.equal(await support.count(), 1)
          assert.ok((await support.innerText()).trim())
          assert.ok(
            (await support.boundingBox())?.height >= 44,
            'Customer support must be a visible touch target'
          )
        }
        if (populatedPricing) {
          for (const model of [
            'gpt-5-mini',
            'claude-haiku-4-5-20251001',
            'google/gemma-4-31b-it:free',
          ]) {
            await page.getByText(model, { exact: true }).first().waitFor()
          }
          for (const vendor of ['OpenAI', 'Anthropic', 'Google']) {
            await page
              .getByRole('button', { name: new RegExp(`^${vendor}\\b`) })
              .waitFor()
          }
          const rows = await page
            .locator('[data-slot="model-price-summary"]')
            .evaluateAll((prices) =>
              prices.map((price) =>
                Math.round(price.getBoundingClientRect().top)
              )
            )
          assert.equal(rows.length, 3)
          assert.equal(new Set(rows).size, width === 1440 ? 1 : 3)
        }
        if (['/dashboard/overview', '/pricing'].includes(destination)) {
          const feedback = page.locator(
            'header [data-testid="feedback-trigger"]'
          )
          await feedback.waitFor()
          assert.equal(await page.getByTestId('feedback-trigger').count(), 1)
          await feedback.click()
          await page.locator('[data-slot="popover-content"] textarea').waitFor()
          await page.keyboard.press('Escape')
          await page
            .locator('[data-slot="popover-content"] textarea')
            .waitFor({ state: 'hidden' })
        }
        if (destination === sessionsPath) {
          const sessions = page.locator('#login-sessions')
          await sessions
            .getByText(/^(Current|当前)$/)
            .first()
            .waitFor()
          await sessions.scrollIntoViewIfNeeded()
          assert.equal(
            await sessions
              .getByRole('button', {
                name: /^(Sign out other sessions|退出其他会话)$/,
              })
              .isDisabled(),
            true
          )
        }
        if (destination === '/ssmcp') {
          const address = page.getByLabel(/^(MCP address|MCP 地址)$/)
          assert.equal(await address.inputValue(), `${origin}/mcp`)
          await page.locator('a[href="/ssmcp/mounts"]').first().waitFor()
        }
        for (const theme of ['light', 'dark']) {
          await page.evaluate((mode) => {
            document.documentElement.classList.toggle('light', mode === 'light')
            document.documentElement.classList.toggle('dark', mode === 'dark')
          }, theme)
          await snapshot(
            page,
            persona,
            destination,
            errors,
            theme === 'dark' ? '-dark' : ''
          )
        }
        await page.evaluate(() =>
          document.documentElement.classList.replace('dark', 'light')
        )
        if (populatedPricing) {
          const search = page.locator(
            'input[aria-keyshortcuts="Control+k Meta+k"]'
          )
          await search.fill('no-such-model-for-catalog-review')
          const reset = page.getByRole('button', {
            name: /^(Clear all filters|清除所有筛选)$/,
          })
          await reset.click()
          assert.equal(await search.inputValue(), '')
          await page.getByText('gpt-5-mini', { exact: true }).first().waitFor()
          await snapshot(page, persona, destination, errors, '-cleared')
        }
        if (destination === '/profile') {
          const tabs = page.locator('.console-page-tabs > [role=tablist]')
          const all = tabs.getByRole('tab')
          for (let index = 1; index < (await all.count()); index += 1) {
            const tab = all.nth(index)
            await tab.click()
            const panelId = await tab.getAttribute('aria-controls')
            assert.ok(panelId)
            await page.locator(`[id="${panelId}"]`).waitFor()
            await snapshot(page, persona, destination, errors, `-tab-${index}`)
          }
        }
        if (destination === '/temporary-activations') {
          // Read both order views. Never click buy, cancel, refund, or history deletion.
          const historyTab = page
            .locator('.console-sms-orders [role=tab]')
            .nth(1)
          if (await historyTab.count()) {
            await historyTab.click()
            await snapshot(page, persona, destination, errors, '-history')
          } else {
            await page
              .getByText(/^(Purchases unavailable|暂不支持购买)$/)
              .waitFor()
          }
          const emailTab = page.getByRole('tab', {
            name: /^(Email address|邮箱地址|电子邮箱|电子邮件地址|邮箱接码)$/,
          })
          if (await emailTab.count()) {
            await emailTab.click()
            await snapshot(page, persona, destination, errors, '-email')
          }
        }
        if (destination === '/wallet') {
          for (const id of [
            'trust-level',
            'subscription-plans',
            'referral-program',
          ]) {
            const summary = page.locator(`#${id} > summary`)
            if (await summary.count()) {
              await summary.click()
              await summary.scrollIntoViewIfNeeded()
              await snapshot(page, persona, destination, errors, `-${id}`)
              await summary.click()
            }
          }
        }
        if (destination === '/ssmcp') {
          // Only read the installer text. Never run a command or write to the clipboard.
          const unix = page.getByRole('textbox', { name: 'Linux / macOS' })
          const windows = page.getByRole('textbox', {
            name: 'Windows PowerShell',
          })
          assert.ok((await unix.inputValue()).includes('/install.sh'))
          await page.getByRole('tab', { name: 'Windows PowerShell' }).click()
          assert.ok((await windows.inputValue()).includes('/install.ps1'))
          assert.equal(await windows.isEditable(), false)
          await snapshot(page, persona, destination, errors, '-windows')
          await page.getByRole('tab', { name: 'Linux / macOS' }).click()
          await unix.waitFor()
        }
        if (destination === '/channels') {
          await checkChannels(page, (suffix) =>
            snapshot(page, persona, destination, errors, suffix)
          )
        }
        if (destination === sessionsPath) {
          const sessions = page.locator('#login-sessions')
          await sessions.locator('details > summary').click()
          await sessions
            .getByText('Local browser preview', { exact: true })
            .waitFor()
          await snapshot(page, persona, destination, errors, '-details')
        }
        if (destination === '/usage-logs/common') {
          const button = page.locator('.console-toolbar button[aria-controls]')
          if (await button.count()) {
            await button.click()
            await snapshot(page, persona, destination, errors, '-filters')
            await button.click()
          }
        }
      } catch (error) {
        report.push({
          persona,
          path: destination,
          width,
          error: String(error),
          errors: [...errors],
        })
        await writeFile(
          path.join(output, 'report.json'),
          JSON.stringify(report, null, 2)
        )
      }
    }
    await context.close()
  }
} finally {
  await writeFile(
    path.join(output, 'report.json'),
    JSON.stringify(report, null, 2)
  )
  await browser.close()
}
assert.ok(report.length > 0, 'No matching review routes')
const failures = report.filter(
  (entry) =>
    entry.error ||
    entry.crash ||
    entry.errors.length ||
    entry.dimensions.scroll > entry.dimensions.width + 1 ||
    entry.dimensions.navigationTabs.some((tabs) =>
      tabs.profileGrid
        ? tabs.rows !== 2 ||
          tabs.columns !== 3 ||
          tabs.targets.length !== 6 ||
          tabs.targets.some((size) => size < 44) ||
          tabs.height > 112 ||
          tabs.overflowing
        : tabs.rows > 1 || tabs.height > 56
    )
)
console.log(
  `Captured ${report.length} route/view states; failures: ${failures.length}`
)
assert.equal(
  failures.length,
  0,
  JSON.stringify(
    failures.map(({ path, error, errors, crash }) => ({
      path,
      error,
      errors,
      crash,
    }))
  )
)
