/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
// Local production bundle with anonymous, read-only fixtures.
import assert from 'node:assert/strict'
import { mkdir, writeFile } from 'node:fs/promises'

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright')
const base = new URL(process.env.HOME_REVIEW_ORIGIN ?? 'http://127.0.0.1:4175')
assert.equal(base.protocol, 'http:')
assert.ok(['127.0.0.1', 'localhost', '[::1]'].includes(base.hostname))
const { origin } = base
const output = process.env.HOME_REVIEW_OUTPUT ?? 'artifacts/home-review'
await mkdir(output, { recursive: true })
const cases = [
  ['mobile', 390, 844, 'light'],
  ['desktop', 1440, 900, 'dark'],
  ['reduced', 320, 740, 'light'],
  ['landscape', 844, 390, 'dark'],
  ['fallback', 390, 844, 'light'],
]
const reads = {
  '/api/setup': { status: true },
  '/api/status': {
    system_name: 'LMM API',
    register_enabled: true,
    password_login_enabled: true,
    assistant: { enabled: false },
    backend_capabilities: { bounty_public_read: false },
  },
  '/api/site/navigation': { value: '{}', revision: 1 },
  '/api/assistant/pre-conversation-presets': { presets: [] },
  '/api/notice': '',
}

function instrument(fallback) {
  if (window !== window.top || location.protocol !== 'http:') return
  localStorage.setItem('i18nextLng', 'zh-CN')
  localStorage.setItem('lmm:source-consent:v2', 'no')
  window.tideDraws = 0
  if (fallback) {
    window.webglBlocked = false
    const get = HTMLCanvasElement.prototype.getContext
    HTMLCanvasElement.prototype.getContext = function (type, ...args) {
      if (/webgl/.test(type)) {
        window.webglBlocked = true
        return null
      }
      return get.call(this, type, ...args)
    }
  }
  const gl = WebGLRenderingContext.prototype
  const draw = gl.drawArrays
  gl.drawArrays = function (...args) {
    const result = draw.apply(this, args)
    if (this.canvas.matches?.('[data-tide]')) window.tideDraws++
    return result
  }
}

async function review(browser, [name, width, height, theme]) {
  const fallback = name === 'fallback'
  const reduced = name === 'reduced'
  const context = await browser.newContext({
    viewport: { width, height },
    hasTouch: width < 1024,
    reducedMotion: reduced ? 'reduce' : 'no-preference',
    serviceWorkers: 'block',
    locale: 'zh-CN',
  })
  const report = { name, width, height, theme, errors: [], draws: {} }
  const page = await context.newPage()
  page.setDefaultTimeout(30_000)
  page.on('pageerror', (error) => report.errors.push(error.message))
  const capture = async (stage) => {
    await page.screenshot({
      path: `${output}/water-${name}-${stage}.png`,
    })
  }
  const checkWidth = async () =>
    assert.ok(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth + 1
      ),
      'Horizontal overflow'
    )
  const count = () => page.evaluate(() => window.tideDraws)
  const moving = async () =>
    page.waitForFunction((n) => window.tideDraws > n, await count())
  const still = async (stage) => {
    // Flush the final invalidation before sampling an idle interval.
    await page.evaluate(async () => {
      await new Promise(requestAnimationFrame)
      await new Promise(requestAnimationFrame)
    })
    const before = await count()
    await page.waitForTimeout(450)
    assert.equal(await count(), before, `Unexpected repaint: ${stage}`)
    report.draws[stage] = before
  }
  try {
    await context.addCookies([
      { name: 'vite-ui-theme', value: theme, url: origin },
      { name: 'lmm_ui_locale', value: 'zh-CN', url: origin },
    ])
    await page.addInitScript(instrument, fallback)
    await page.route('**/*', (route) => {
      const request = route.request()
      const url = new URL(request.url())
      if (url.origin !== origin) return route.abort('blockedbyclient')
      if (url.pathname === '/api/user/auth/refresh') {
        return route.fulfill({ status: 401, json: { success: false } })
      }
      if (
        !['GET', 'HEAD'].includes(request.method()) ||
        url.pathname.startsWith('/core/')
      ) {
        report.errors.push(`${request.method()} ${url.pathname}`)
        return route.abort('blockedbyclient')
      }
      if (!url.pathname.startsWith('/api/')) return route.continue()
      return route.fulfill({
        json: { success: true, data: reads[url.pathname] ?? [] },
      })
    })
    await page.goto(origin, { waitUntil: 'domcontentloaded' })
    const login = page.locator('[data-account-action]')
    const toggle = page.locator('[data-tide-toggle]:visible')
    const pause = page.locator('[data-motion-toggle]')
    await login.waitFor()
    await toggle.waitFor()
    await page.locator(`html.${theme}`).waitFor()
    await page
      .locator('.lmm-home[data-motion]:not([data-motion="loading"])')
      .waitFor()
    if (!fallback) {
      await page.locator('canvas[data-tide][data-ready]').waitFor()
      assert.ok((await count()) > 0, 'No water rendered')
    }
    await page.evaluate(() => document.fonts.ready)
    // Let the poster fade in before taking the first visual reference.
    if (!reduced) await page.waitForTimeout(350)
    await capture(theme)
    await checkWidth()
    const next = theme === 'light' ? 'dark' : 'light'
    const before = await count()
    await toggle.click()
    await page.locator(`html.${next}`).waitFor()
    if (!fallback) {
      await page.waitForFunction((n) => window.tideDraws > n, before)
    }
    await page.waitForTimeout(500)
    await capture(next)
    await checkWidth()
    report.draws.themed = await count()
    if (fallback) {
      assert.ok(
        await page.evaluate(() => window.webglBlocked),
        'Missing fallback exercise'
      )
      assert.equal(await count(), 0)
      assert.equal(
        await page.locator('canvas[data-tide][data-ready]').count(),
        0
      )
    } else if (reduced) {
      await page.locator('.lmm-home[data-motion="reduced"]').waitFor()
      assert.equal(await pause.isVisible(), false)
      await still('reduced')
    } else {
      await moving()
      await pause.click()
      await page.locator('.lmm-home[data-motion="paused"]').waitFor()
      await still('paused')
      await pause.click()
      await page.locator('.lmm-home[data-motion="playing"]').waitFor()
      await moving()
      report.draws.resumed = await count()
    }
    await login.focus()
    await page.keyboard.press('Enter')
    await page.waitForURL(
      (url) =>
        url.pathname === '/sign-in' &&
        url.searchParams.get('redirect') === '/dashboard'
    )
    await page.locator('input[autocomplete="username"]').waitFor()
    await checkWidth()
    await still('leftHome')
  } catch (error) {
    report.errors.push(String(error))
    await capture('failure').catch(() => undefined)
  } finally {
    await context.close()
  }
  return report
}

const browser = await chromium.launch({
  headless: true,
  args: ['--enable-unsafe-swiftshader'],
  executablePath: process.env.CHROME_PATH || undefined,
})
const reports = []
try {
  for (const scenario of cases) {
    const report = await review(browser, scenario)
    reports.push(report)
    console.log(JSON.stringify(report))
    await writeFile(
      `${output}/water-results.json`,
      JSON.stringify(reports, null, 2)
    )
  }
} finally {
  await browser.close()
}
assert.deepEqual(
  reports.filter((report) => report.errors.length),
  []
)
