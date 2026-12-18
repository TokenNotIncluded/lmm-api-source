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
  ['mobile', 390, 765, 'light'],
  ['short', 360, 690, 'dark'],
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
    window.artBlocked = false
    const get = HTMLCanvasElement.prototype.getContext
    HTMLCanvasElement.prototype.getContext = function (type, ...args) {
      if (type === '2d' && this.matches('[data-tide]')) {
        window.artBlocked = true
        return null
      }
      return get.call(this, type, ...args)
    }
  }
  const prototype = CanvasRenderingContext2D.prototype
  const draw = prototype.drawImage
  prototype.drawImage = function (...args) {
    const result = draw.apply(this, args)
    if (this.canvas.matches?.('[data-tide]')) window.tideDraws++
    return result
  }
}

async function checkMobileMenu(page, capture) {
  const menuButton = page.locator(
    'header button[aria-controls="public-mobile-navigation"]:visible'
  )
  await menuButton.waitFor()
  const row = await menuButton.evaluate((button) => {
    const header = button.closest('header')
    const bounds = header.getBoundingClientRect()
    const centers = [...header.querySelectorAll('button, a[href]')]
      .filter(
        (el) =>
          el.getClientRects().length &&
          getComputedStyle(el).visibility !== 'hidden'
      )
      .map((el) => {
        const box = el.getBoundingClientRect()
        return box.y + box.height / 2
      })
    return { height: bounds.height, centers }
  })
  assert.ok(
    row.height <= 80 &&
      row.centers.length >= 3 &&
      Math.max(...row.centers) - Math.min(...row.centers) < 5,
    `Expected one header row: ${JSON.stringify(row)}`
  )
  await menuButton.click()
  const menu = page.locator('#public-mobile-navigation[aria-hidden="false"]')
  await menu.waitFor()
  assert.equal(await menuButton.getAttribute('aria-expanded'), 'true')
  for (const path of ['/pricing', '/developers']) {
    await menu.locator(`a[href="${path}"]`).click({ trial: true })
  }
  const language = menu.getByRole('button', {
    name: /^(Change language|更改语言)/,
  })
  await language.click({ trial: true })
  await capture('menu')
  await page.keyboard.press('Escape')
  await menu.waitFor({ state: 'hidden' })
  assert.equal(await menuButton.getAttribute('aria-expanded'), 'false')
  assert.ok(await menuButton.evaluate((el) => document.activeElement === el))
  return row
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
    const login = page.locator('header [data-account-action]:visible')
    const toggle = page.locator('header button[data-tide-toggle]:visible')
    const home = page.locator('.lmm-home')
    const canvas = home.locator('canvas[data-tide]')
    const art = home.locator('[data-illustration-toggle]')
    const mode = async (value) =>
      home.locator(`canvas[data-illustration="${value}"]`).waitFor()
    const sample = () =>
      canvas.evaluate((el) =>
        Array.from(
          el
            .getContext('2d')
            .getImageData(
              Math.floor(el.width * 0.5),
              Math.floor(el.height * 0.14),
              1,
              1
            ).data
        )
      )
    const pause = home.locator('[data-motion-toggle]')
    await login.waitFor()
    await toggle.waitFor()
    await page.locator(`html.${theme}`).waitFor()
    await page
      .locator('.lmm-home[data-motion]:not([data-motion="loading"])')
      .waitFor()
    assert.equal(await page.locator('[data-tide-toggle]:visible').count(), 1)
    assert.equal(await page.locator('[data-account-action]:visible').count(), 1)
    assert.equal(await home.locator('canvas').count(), 1)
    assert.equal(await canvas.count(), 1)
    assert.equal(await pause.count(), 1)
    assert.equal(await page.locator('.lmm-poster-art, [data-film]').count(), 0)
    if (!fallback) {
      await page.locator('canvas[data-tide][data-ready]').waitFor()
      assert.ok((await count()) > 0, 'No illustration rendered')
    }
    await page.evaluate(() => document.fonts.ready)
    if (!fallback) await mode('color')
    const placement = await canvas.boundingBox()
    assert.ok(
      placement &&
        Math.abs(placement.y) <= 1 &&
        Math.abs(placement.height - height) <= 1,
      JSON.stringify(placement)
    )
    assert.equal(
      await page
        .locator('header')
        .first()
        .evaluate((el) => getComputedStyle(el).backgroundColor),
      'rgba(0, 0, 0, 0)'
    )
    assert.equal(await toggle.locator('svg:visible').count(), 1)
    assert.equal(
      await toggle.getAttribute('aria-pressed'),
      String(theme === 'dark')
    )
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
    assert.equal(await toggle.locator('svg:visible').count(), 1)
    assert.equal(
      await toggle.getAttribute('aria-pressed'),
      String(next === 'dark')
    )
    await capture(next)
    await checkWidth()
    report.draws.themed = await count()
    if (width < 960) {
      report.header = await checkMobileMenu(page, capture)
      await checkWidth()
    }
    if (!fallback) {
      const rect = await canvas.boundingBox()
      assert.ok(rect && rect.width && rect.height)
      const x = rect.x + rect.width * 0.64
      const y = rect.y + rect.height * 0.48
      await art.waitFor()
      const color = await sample()
      if (reduced) await art.click()
      else {
        if (width < 1024) await page.touchscreen.tap(x, y)
        else await page.mouse.click(x, y)
        await mode('painting')
        if (name === 'mobile') {
          await page.waitForTimeout(330)
          await capture('painting')
          await art.click()
          await mode('color')
          await art.click()
        }
      }
      await mode('ink')
      assert.notDeepEqual(
        color,
        await sample(),
        'The pigment must visibly change'
      )
      assert.equal(
        await page.evaluate(() => localStorage.getItem('lmm:coast:v1')),
        'ink'
      )
      await capture('ink')
      if (name === 'mobile') {
        await toggle.click()
        await page.locator(`html.${theme}`).waitFor()
        await page.waitForTimeout(550)
        await mode('ink')
        await capture('ink-day')
        await page.reload({ waitUntil: 'domcontentloaded' })
        await mode('ink')
        await page.waitForTimeout(475)
        await mode('ink')
        await art.waitFor()
      }
      await art.focus()
      await page.keyboard.press('Enter')
      await mode('color')
      assert.equal(
        await page.evaluate(() => localStorage.getItem('lmm:coast:v1')),
        'color'
      )
      await checkWidth()
    }
    if (fallback) {
      assert.equal(await art.isVisible(), false)
      assert.ok(
        await page.evaluate(() => window.artBlocked),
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
      assert.equal(await canvas.getAttribute('data-illustration'), 'color')
    } else {
      await moving()
      await pause.click()
      await page.locator('.lmm-home[data-motion="paused"]').waitFor()
      await still('paused')
      await art.click()
      await mode('ink')
      await still('pausedInk')
      await art.click()
      await mode('color')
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
    if (name === 'mobile') await capture('login')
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
