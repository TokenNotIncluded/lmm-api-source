/* Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later. */
// Exercise the real production bundle with fictional, read-only API fixtures.
import assert from 'node:assert/strict'
import { mkdir, writeFile } from 'node:fs/promises'

const playwright = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright')
const chromium = playwright.chromium ?? playwright.default.chromium
const origin = process.env.HOME_REVIEW_ORIGIN ?? 'http://127.0.0.1:4175'
const output = process.env.HOME_REVIEW_OUTPUT ?? 'artifacts/home-review'
assert.ok(
  ['127.0.0.1', 'localhost', '[::1]'].includes(new URL(origin).hostname)
)
await mkdir(output, { recursive: true })
const browser = await chromium.launch({
  headless: true,
  args: ['--enable-unsafe-swiftshader'],
  executablePath: process.env.CHROME_PATH || undefined,
})
const results = []
const cases = []
for (const [width, height] of [
  [1440, 1000],
  [834, 1000],
  [390, 844],
  [320, 740],
]) {
  for (const theme of ['light', 'dark']) {
    for (const language of ['zh-CN', 'en']) {
      for (const motion of ['no-preference', 'reduce']) {
        cases.push({
          name: `${width}-${theme}-${language}-${motion}`,
          width,
          height,
          theme,
          language,
          motion,
        })
      }
    }
  }
}
// Extra aspect ratios and longer translations remain available on demand.
const extraCases = [
  ['narrow-desktop', 900, 900, 'en'],
  ['laptop', 1280, 720, 'en'],
  ['landscape', 844, 390, 'en'],
  ['short-phone', 390, 667, 'zh-CN'],
  ['french', 390, 844, 'fr'],
  ['russian', 390, 844, 'ru'],
  ['assistant-enabled', 390, 844, 'zh-CN'],
].map(([name, width, height, language]) => ({
  name,
  width,
  height,
  language,
  theme: 'light',
  motion: 'no-preference',
  assistantEnabled: name === 'assistant-enabled',
}))
const requested = process.env.HOME_REVIEW_CASES?.split(',')
const aliases = {
  desktop: '1440-light-zh-CN-no-preference',
  mobile: '390-light-zh-CN-no-preference',
  compact: '320-light-zh-CN-no-preference',
  tablet: '834-light-zh-CN-no-preference',
  english: '390-light-en-no-preference',
  dark: '1440-dark-zh-CN-no-preference',
  reduced: '390-light-zh-CN-reduce',
  'desktop-reduced': '1440-light-en-reduce',
}
const available = [
  ...cases,
  ...extraCases,
  ...Object.entries(aliases).map(([name, target]) => ({
    ...cases.find((entry) => entry.name === target),
    name,
  })),
]
if (requested) {
  assert.ok(requested.length > 0)
  for (const name of requested) {
    assert.ok(
      available.some((entry) => entry.name === name),
      `Unknown case: ${name}`
    )
  }
}
const selected = requested
  ? available.filter(({ name }) => requested.includes(name))
  : [
      ...cases,
      ...extraCases.filter(({ name }) =>
        ['laptop', 'landscape'].includes(name)
      ),
    ]

async function settle(page) {
  await page.evaluate(async () => {
    await document.fonts.ready
    await new Promise(requestAnimationFrame)
    await new Promise(requestAnimationFrame)
    await Promise.all(
      document
        .getAnimations()
        .filter((animation) =>
          Number.isFinite(animation.effect?.getComputedTiming().endTime)
        )
        .map((animation) => animation.finished.catch(() => undefined))
    )
  })
}

async function paints(page) {
  return page.evaluate(() => ({ ...window.__lmmHomeReviewPaints }))
}

async function assertStill(page, label) {
  await settle(page)
  const before = await paints(page)
  // A measured interval distinguishes a still frame from an endless redraw loop.
  await page.waitForTimeout(300)
  const after = await paints(page)
  assert.equal(after.total, before.total, `${label}: canvas keeps drawing`)
  return { before: before.total, after: after.total }
}

async function assertMoving(page, label) {
  const before = await paints(page)
  await page.waitForFunction(
    (count) => window.__lmmHomeReviewPaints.total > count,
    before.total,
    { timeout: 5000 }
  )
  const after = await paints(page)
  assert.ok(after.total > before.total, `${label}: animation did not resume`)
  return { before: before.total, after: after.total }
}

async function assertTarget(locator, label) {
  const target = await locator.evaluate((element) => {
    const box = element.getBoundingClientRect()
    const hit = document.elementFromPoint(
      box.x + box.width / 2,
      box.y + box.height / 2
    )
    const describe = (node) =>
      node && {
        tag: node.tagName.toLowerCase(),
        class: node.getAttribute('class'),
      }
    return {
      x: box.x,
      y: box.y,
      width: box.width,
      height: box.height,
      element: describe(element),
      hit: describe(hit),
      scrollMarginBlockStart: getComputedStyle(element).scrollMarginBlockStart,
      headerBottom:
        document.querySelector('.forge-public-header')?.getBoundingClientRect()
          .bottom ?? null,
      unobstructed: hit === element || element.contains(hit),
    }
  })
  const details = JSON.stringify(target)
  assert.ok(
    target.width >= 44 && target.height >= 44,
    `${label}: small target ${details}`
  )
  assert.ok(target.unobstructed, `${label}: target is covered ${details}`)
}

try {
  for (const scenario of selected) {
    const { name, width, height, theme, motion, language, assistantEnabled } =
      scenario
    const context = await browser.newContext({
      viewport: { width, height },
      locale: { en: 'en-US', 'zh-CN': 'zh-CN', fr: 'fr-FR', ru: 'ru-RU' }[
        language
      ],
      hasTouch: width < 1024,
      reducedMotion: motion,
      serviceWorkers: 'block',
    })
    await context.addCookies([
      { name: 'vite-ui-theme', value: theme, url: origin },
      { name: 'lmm_ui_locale', value: language, url: origin },
    ])
    await context.addInitScript((lang) => {
      if (!/^https?:$/.test(location.protocol)) return
      localStorage.setItem('i18nextLng', lang)
      localStorage.setItem('lmm:source-consent:v2', 'no')
      window.__lmmHomeReviewPaints = {
        total: 0,
        detached: 0,
        document: performance.timeOrigin,
      }
      // Count writes to real home canvases, including a detached canvas if cleanup fails.
      const gl = CanvasRenderingContext2D.prototype
      const draw = gl.drawImage
      gl.drawImage = function (...args) {
        if (this.canvas.matches?.('[data-tide]')) {
          window.__lmmHomeReviewPaints.total += 1
          if (!this.canvas.isConnected) {
            window.__lmmHomeReviewPaints.detached += 1
          }
        }
        return draw.apply(this, args)
      }
    }, language)
    const errors = []
    await context.route('**/*', (route) => {
      const request = route.request()
      const url = new URL(request.url())
      if (url.origin !== origin) return route.abort('blockedbyclient')
      if (!url.pathname.startsWith('/api/')) return route.continue()
      if (url.pathname === '/api/user/auth/refresh') {
        return route.fulfill({ status: 401, json: { success: false } })
      }
      if (!['GET', 'HEAD'].includes(request.method())) {
        errors.push(
          `Unexpected API mutation: ${request.method()} ${url.pathname}`
        )
        return route.abort('blockedbyclient')
      }
      let data = []
      if (url.pathname === '/api/setup') data = { status: true }
      if (url.pathname === '/api/status') {
        data = {
          system_name: 'LMM',
          register_enabled: true,
          password_login_enabled: true,
          assistant: { enabled: !!assistantEnabled },
          backend_capabilities: { bounty_public_read: false },
        }
      }
      if (url.pathname === '/api/site/navigation') {
        data = { value: '{}', revision: 1 }
      }
      if (url.pathname === '/api/assistant/pre-conversation-presets') {
        data = { presets: [] }
      }
      if (url.pathname === '/api/notice') data = ''
      return route.fulfill({ json: { success: true, data } })
    })
    const page = await context.newPage()
    page.setDefaultTimeout(12000)
    page.on('pageerror', (error) => errors.push(error.message))
    const evidence = { ...scenario, screenshots: [], checks: {} }
    const capture = async (stage, fullPage = false) => {
      const screenshot = `${name}-${stage}.png`
      await page.screenshot({ path: `${output}/${screenshot}`, fullPage })
      evidence.screenshots.push(screenshot)
    }
    try {
      await page.goto(origin, { waitUntil: 'networkidle' })
      await page.locator('#lmm-home-title').waitFor()
      await page.waitForFunction(() =>
        ['playing', 'reduced'].includes(
          document.querySelector('.lmm-home')?.dataset.motion
        )
      )
      await settle(page)
      const home = page.locator('.lmm-home')
      assert.equal(await page.locator('html').getAttribute('lang'), language)
      assert.equal(await home.locator('h1').count(), 1)
      assert.equal(await home.locator('h1').textContent(), 'LMM')
      assert.equal(await home.locator('canvas').count(), 1)
      assert.doesNotMatch(
        await home.innerText(),
        /One API|Many models|OpenAI|Claude|Gemini|中转|多种模型/i
      )
      assert.equal(
        await home
          .locator('[data-cinema-jump], [data-protocol], .lmm-endpoints')
          .count(),
        0
      )
      assert.equal(await home.locator('a').count(), 0)
      const primary = page.locator('header [data-account-action]')
      await primary.waitFor()
      assert.equal(await page.locator('a[href="/ssmcp"]').count(), 0)
      assert.equal(await page.locator('a[href^="/sign-in"]').count(), 1)
      await assertTarget(primary, `${name}: account action`)
      const bounds = await home.evaluate((element) => {
        const action = document
          .querySelector('header [data-account-action]')
          .getBoundingClientRect()
        const surface = element
          .querySelector('[data-tide]')
          .getBoundingClientRect()
        return {
          width: document.documentElement.scrollWidth,
          actionBottom: action.bottom,
          spacing:
            element.querySelector('h1').getBoundingClientRect().top -
            action.bottom,
          bleed: Math.abs(surface.top) + Math.abs(surface.bottom - innerHeight),
          center: surface.left + surface.width / 2,
        }
      })
      assert.ok(
        bounds.width <= width &&
          bounds.actionBottom <= height + 1 &&
          bounds.bleed < 2 &&
          bounds.spacing >= -1,
        JSON.stringify(bounds)
      )
      assert.ok(Math.abs(bounds.center - width / 2) < 2)
      evidence.checks.initial = bounds
      await capture('initial')

      const toggle = home.locator('[data-motion-toggle]')
      const heroCanvas = home.locator('canvas[data-tide]')
      await heroCanvas.scrollIntoViewIfNeeded()
      await home.locator('canvas[data-tide][data-ready]').waitFor()
      assert.ok(
        (await paints(page)).total > 0,
        `${name}: hero frame was not painted`
      )
      if (motion === 'reduce') {
        assert.equal(await toggle.isVisible(), false)
        assert.equal(await home.getAttribute('data-motion'), 'reduced')
        evidence.checks.reduced = await assertStill(page, name)
      } else {
        evidence.checks.playing = await assertMoving(page, name)
        await toggle.scrollIntoViewIfNeeded()
        await assertTarget(toggle, `${name}: pause`)
        await toggle.click()
        assert.equal(await toggle.getAttribute('aria-pressed'), 'true')
        assert.equal(await home.getAttribute('data-motion'), 'paused')
        await heroCanvas.scrollIntoViewIfNeeded()
        evidence.checks.paused = await assertStill(page, name)
        await toggle.scrollIntoViewIfNeeded()
        await toggle.click()
        assert.equal(await toggle.getAttribute('aria-pressed'), 'false')
        assert.equal(await home.getAttribute('data-motion'), 'playing')
        await heroCanvas.scrollIntoViewIfNeeded()
        evidence.checks.resumed = await assertMoving(page, name)
      }

      assert.equal(await home.locator('.lmm-poster-art').count(), 0)
      await capture('tide')
      if (
        [1440, 390].includes(width) &&
        theme === 'dark' &&
        language === 'zh-CN'
      ) {
        const box = await heroCanvas.boundingBox()
        const x = box.x + box.width * 0.76
        const y = box.y + box.height * 0.5
        if (width < 1024) await page.touchscreen.tap(x, y)
        else await page.mouse.click(x, y)
        if (motion === 'reduce') {
          await assertStill(page, name)
        } else {
          await page.waitForTimeout(100)
          await capture('press')
          await page.waitForTimeout(280)
          await capture('wave')
          await page.waitForTimeout(520)
          await capture('settled')
        }
      }
      await primary.scrollIntoViewIfNeeded()
      await assertTarget(primary, `${name}: primary keyboard entry`)
      const beforeNavigation = await paints(page)
      await primary.focus()
      await primary.press('Enter')
      await page.waitForURL(
        (url) =>
          url.pathname === '/sign-in' &&
          url.searchParams.get('redirect') === '/dashboard'
      )
      await page.locator('input[autocomplete="username"]').waitFor()
      assert.equal(await page.locator('[data-tide]').count(), 0)
      evidence.checks.afterNavigation = await assertStill(
        page,
        `${name}: left home`
      )
      const signInWidth = await page.evaluate(
        () => document.documentElement.scrollWidth
      )
      assert.ok(signInWidth <= width + 1, `${name}: sign-in overflows`)
      if (motion === 'no-preference') await capture('sign-in', true)
      const afterNavigation = await paints(page)
      assert.equal(
        afterNavigation.detached,
        0,
        'A detached home canvas kept drawing'
      )
      evidence.checks.navigation = {
        path: new URL(page.url()).pathname,
        sameDocument: beforeNavigation.document === afterNavigation.document,
      }
      assert.deepEqual(
        errors,
        [],
        `${name}: browser exceptions or unexpected requests`
      )
      results.push({ ...evidence, errors })
      console.log(`PASS ${name}`)
    } catch (error) {
      await capture('failure').catch(() => undefined)
      results.push({ ...evidence, failure: String(error), errors })
      console.error(`FAIL ${name}: ${error}`)
    } finally {
      await context.close()
    }
  }
  await writeFile(`${output}/results.json`, JSON.stringify(results, null, 2))
  const failures = results.filter((result) => result.failure)
  console.log(JSON.stringify({ cases: results.length, failures }))
  assert.deepEqual(failures, [], 'Homepage browser review failed')
} finally {
  await browser.close()
}
