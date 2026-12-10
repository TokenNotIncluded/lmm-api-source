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

async function chapterState(home, chapter, immersive) {
  const state = await home.evaluate((element) => ({
    active: Number(
      element.querySelector('[data-cinema-inner]').dataset.chapter
    ),
    selected: [...element.querySelectorAll('[data-cinema-jump]')]
      .filter((button) => button.getAttribute('aria-pressed') === 'true')
      .map((button) => Number(button.dataset.cinemaJump)),
    panels: [...element.querySelectorAll('[data-cinema-panel]')].map(
      (panel) => ({
        chapter: Number(panel.dataset.cinemaPanel),
        inert: panel.inert,
        hidden: panel.getAttribute('aria-hidden'),
      })
    ),
    overflow: document.documentElement.scrollWidth - innerWidth,
  }))
  assert.equal(state.active, chapter)
  assert.deepEqual(state.selected, [chapter])
  for (const panel of state.panels) {
    const hidden = immersive && panel.chapter !== chapter
    assert.equal(panel.inert, hidden, `Chapter ${panel.chapter}: inert state`)
    assert.equal(
      panel.hidden,
      String(hidden),
      `Chapter ${panel.chapter}: aria-hidden`
    )
  }
  assert.ok(state.overflow <= 1, 'Horizontal document overflow')
  return state
}

async function waitForChapter(page, chapter) {
  await page.waitForFunction(
    (value) => {
      const root = document.querySelector('.lmm-home')
      const inner = root?.querySelector('[data-cinema-inner]')
      const selected = root?.querySelector(
        `[data-cinema-jump="${value}"][aria-pressed="true"]`
      )
      const progress = Number(inner?.style.getPropertyValue('--scene-progress'))
      return (
        Number(inner?.dataset.chapter) === value &&
        !!selected &&
        (root.dataset.cinemaLayout !== 'immersive' ||
          Math.abs(progress - value) < 0.025)
      )
    },
    chapter,
    { timeout: 8000 }
  )
  await settle(page)
}

async function scrollProgress(home, progress) {
  // Use the actual scroll container and DOM geometry; no internal motion API.
  return home.evaluate((root, value) => {
    const cinema = root.querySelector('[data-cinema]')
    const inner = root.querySelector('[data-cinema-inner]')
    const rect = cinema.getBoundingClientRect()
    const top = Number.parseFloat(getComputedStyle(inner).top) || 0
    const lastChapter = root.querySelectorAll('[data-cinema-panel]').length - 1
    const distance =
      rect.top -
      top +
      ((rect.height - inner.getBoundingClientRect().height) * value) /
        lastChapter
    let parent = cinema.parentElement
    while (
      parent &&
      (!/(auto|scroll)/.test(getComputedStyle(parent).overflowY) ||
        parent.scrollHeight <= parent.clientHeight)
    ) {
      parent = parent.parentElement
    }
    ;(parent ?? window).scrollBy({ top: distance, behavior: 'instant' })
    return { requestedProgress: value, distance }
  }, progress)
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
      for (const method of [
        'putImageData',
        'drawImage',
        'fillRect',
        'clearRect',
      ]) {
        const original = CanvasRenderingContext2D.prototype[method]
        CanvasRenderingContext2D.prototype[method] = function (...args) {
          if (this.canvas.matches('[data-film], [data-chapter-film]')) {
            window.__lmmHomeReviewPaints.total += 1
            if (!this.canvas.isConnected)
              window.__lmmHomeReviewPaints.detached += 1
          }
          return original.apply(this, args)
        }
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
      if (url.pathname === '/api/site/navigation')
        data = { value: '{}', revision: 1 }
      if (url.pathname === '/api/assistant/pre-conversation-presets')
        data = { presets: [] }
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
      const immersive =
        (await home.getAttribute('data-cinema-layout')) === 'immersive'
      evidence.layout = immersive ? 'immersive' : 'stacked'
      const innerPosition = await home
        .locator('[data-cinema-inner]')
        .evaluate((inner) => getComputedStyle(inner).position)
      assert.equal(
        innerPosition,
        immersive ? 'sticky' : 'relative',
        `${name}: CSS and motion layout disagree`
      )
      if (['laptop', 'landscape'].includes(name)) {
        assert.equal(
          immersive,
          false,
          `${name}: short screens need a stacked layout`
        )
      }
      assert.equal(await page.locator('html').getAttribute('lang'), language)
      assert.equal(await home.locator('h1').count(), 1)
      assert.equal(await home.locator('[data-cinema-panel]').count(), 4)
      assert.equal(await home.locator('canvas[data-film]').count(), 1)
      assert.equal(await home.locator('[data-account-action]').count(), 1)
      assert.ok(
        (await home.locator('.lmm-intro .lmm-home-eyebrow').innerText()).trim()
      )
      assert.deepEqual(
        await home
          .locator('[data-cinema-jump]')
          .evaluateAll((buttons) =>
            buttons.map((button) => Number(button.dataset.cinemaJump))
          ),
        [0, 1, 2, 3]
      )
      await waitForChapter(page, 0)
      evidence.checks.initial = await chapterState(home, 0, immersive)
      const primary = home.locator('.lmm-intro-actions [data-account-action]')
      await primary.waitFor()
      assert.equal(await home.locator('.lmm-intro-actions a').count(), 2)
      assert.equal(await page.locator('a[href="/ssmcp"]').count(), 0)
      for (const action of await home.locator('.lmm-intro-actions a').all()) {
        await action.scrollIntoViewIfNeeded()
        await assertTarget(action, `${name}: intro action`)
      }
      // Inspect the actual initial frame before visiting lower chapters.
      await home.locator('#lmm-home-title').scrollIntoViewIfNeeded()
      await waitForChapter(page, 0)
      await capture('initial')

      const toggle = home.locator('[data-motion-toggle]')
      const heroCanvas = home.locator('canvas[data-film]')
      await heroCanvas.scrollIntoViewIfNeeded()
      await home.locator('canvas[data-film][data-ready]').waitFor()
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
        // In a stacked layout, the top control and hero may occupy different screens.
        // Sample the visible artwork so offscreen suspension is not mistaken for pause.
        await heroCanvas.scrollIntoViewIfNeeded()
        evidence.checks.paused = await assertStill(page, name)
        await toggle.scrollIntoViewIfNeeded()
        await toggle.click()
        assert.equal(await toggle.getAttribute('aria-pressed'), 'false')
        assert.equal(await home.getAttribute('data-motion'), 'playing')
        await heroCanvas.scrollIntoViewIfNeeded()
        evidence.checks.resumed = await assertMoving(page, name)
      }

      evidence.checks.chapters = []
      for (const chapter of [1, 2, 3]) {
        const jump = home.locator(`[data-cinema-jump="${chapter}"]`)
        await jump.scrollIntoViewIfNeeded()
        await assertTarget(jump, `${name}: chapter ${chapter}`)
        // Keyboard activation verifies the same route through the chapter control.
        await jump.focus()
        await jump.press('Enter')
        await waitForChapter(page, chapter)
        evidence.checks.chapters.push(
          await chapterState(home, chapter, immersive)
        )
        await capture(`chapter-${chapter}`)
      }

      if (immersive) {
        // A paused native scroll gives a reproducible midpoint for visual inspection.
        await toggle.click()
        assert.equal(await home.getAttribute('data-motion'), 'paused')
        evidence.checks.midpointScroll = await scrollProgress(home, 0.5)
        await page.waitForFunction(() => {
          const inner = document.querySelector('[data-cinema-inner]')
          return (
            Math.abs(
              Number(inner.style.getPropertyValue('--scene-progress')) - 0.5
            ) < 0.025
          )
        })
        await settle(page)
        await capture('transition-midpoint')
        evidence.checks.midpointStill = await assertStill(
          page,
          `${name}: midpoint`
        )
        // Further native scrolling must continue to the adjacent chapter.
        await scrollProgress(home, 1)
        await waitForChapter(page, 1)
        evidence.checks.nativeScroll = await chapterState(home, 1, true)
        await toggle.click()
      } else {
        const adjacent = home.locator('[data-cinema-panel="3"]')
        await adjacent.evaluate((panel) =>
          panel.scrollIntoView({ block: 'start', behavior: 'instant' })
        )
        await waitForChapter(page, 3)
        evidence.checks.nativeScroll = await chapterState(home, 3, false)
        if (motion === 'reduce')
          evidence.checks.reducedAfterScroll = await assertStill(page, name)
        await capture('stacked-page', true)
      }

      const first = home.locator('[data-cinema-jump="0"]')
      await first.scrollIntoViewIfNeeded()
      await first.click()
      await waitForChapter(page, 0)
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
      assert.equal(
        await page.locator('[data-film], [data-chapter-film]').count(),
        0
      )
      evidence.checks.afterNavigation = await assertStill(
        page,
        `${name}: left home`
      )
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
