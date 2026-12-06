/* Copyright (C) 2026 LIghtJUNction. AGPL-3.0-or-later. */
// Render the real production bundle with fictional, read-only API fixtures.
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
try {
  for (const [
    name,
    width,
    height,
    theme,
    motion,
    language,
    assistantEnabled,
  ] of [
    ['desktop', 1440, 1000, 'light', 'no-preference', 'zh-CN'],
    ['mobile', 390, 844, 'light', 'no-preference', 'zh-CN'],
    ['compact', 320, 740, 'light', 'no-preference', 'zh-CN'],
    ['tablet', 768, 1024, 'light', 'no-preference', 'zh-CN'],
    ['english', 390, 844, 'light', 'no-preference', 'en'],
    ['dark', 1440, 1000, 'dark', 'no-preference', 'zh-CN'],
    ['reduced', 390, 844, 'light', 'reduce', 'zh-CN'],
    ['desktop-reduced', 1440, 1000, 'light', 'reduce', 'en'],
    ['narrow-desktop', 900, 900, 'light', 'no-preference', 'en'],
    ['laptop', 1280, 720, 'light', 'no-preference', 'en'],
    ['landscape', 844, 390, 'light', 'no-preference', 'en'],
    ['short-phone', 390, 667, 'light', 'no-preference', 'zh-CN'],
    ['french', 390, 844, 'light', 'no-preference', 'fr'],
    ['russian', 390, 844, 'light', 'no-preference', 'ru'],
    ['assistant-enabled', 390, 844, 'light', 'no-preference', 'zh-CN', true],
  ].filter(
    ([name]) =>
      !process.env.HOME_REVIEW_CASES ||
      process.env.HOME_REVIEW_CASES.split(',').includes(name)
  )) {
    const context = await browser.newContext({
      viewport: { width, height },
      locale: { en: 'en-US', 'zh-CN': 'zh-CN', fr: 'fr-FR', ru: 'ru-RU' }[
        language
      ],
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
    }, language)
    await context.route('**/*', (route) => {
      const url = new URL(route.request().url())
      if (url.origin !== origin) return route.abort('blockedbyclient')
      if (!url.pathname.startsWith('/api/')) return route.continue()
      if (url.pathname === '/api/user/auth/refresh') {
        return route.fulfill({ status: 401, json: { success: false } })
      }
      let data = []
      if (url.pathname === '/api/setup') data = { status: true }
      if (url.pathname === '/api/status') {
        data = {
          system_name: 'LMM',
          register_enabled: true,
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
    const errors = []
    page.on('pageerror', (error) => errors.push(error.message))
    try {
      await page.goto(origin, { waitUntil: 'networkidle' })
      await page.locator('#lmm-home-title').waitFor()
      await page.evaluate(() => document.fonts.ready)
      assert.equal(await page.locator('html').getAttribute('lang'), language)
      const home = page.locator('.lmm-home')
      assert.equal(await home.locator('h1').count(), 1)
      assert.equal(
        await home
          .locator('h2, canvas, [data-cinema-jump], [data-motion-toggle]')
          .count(),
        0
      )
      assert.equal(await page.locator('.home-directory-link').count(), 0)
      assert.equal(await home.locator('a[href="/ssmcp"]').count(), 1)
      assert.equal(await home.locator('[data-account-action]').count(), 1)
      for (const path of [
        '/store',
        '/pricing',
        '/developers',
        '/ai-directory',
      ]) {
        await home.locator(`.lmm-home-links a[href="${path}"]`).waitFor()
      }
      const metrics = await home.evaluate((element) => ({
        width: window.innerWidth,
        scrollWidth: document.documentElement.scrollWidth,
        height: element.getBoundingClientRect().height,
        animated: element
          .getAnimations({ subtree: true })
          .filter((animation) => animation.playState === 'running').length,
      }))
      assert.ok(
        metrics.scrollWidth <= width + 1,
        `${name}: horizontal overflow`
      )
      assert.ok(
        metrics.height < 850,
        `${name}: homepage has a long scroll runway`
      )
      assert.equal(metrics.animated, 0, `${name}: homepage starts an animation`)
      for (const entry of await home
        .locator('.lmm-intro-actions a, .lmm-home-links a')
        .all()) {
        await entry.scrollIntoViewIfNeeded()
        const target = await entry.evaluate((element) => {
          const rect = element.getBoundingClientRect()
          const hit = document.elementFromPoint(
            rect.x + rect.width / 2,
            rect.y + rect.height / 2
          )
          return {
            width: rect.width,
            height: rect.height,
            unobstructed: hit === element || element.contains(hit),
          }
        })
        assert.ok(
          target.width >= 44 && target.height >= 44,
          `${name}: small action target`
        )
        assert.ok(target.unobstructed, `${name}: action is covered`)
      }
      await page.evaluate(() => {
        window.scrollTo({ top: 0, behavior: 'instant' })
        const label = document.createElement('div')
        label.textContent = 'SYNTHETIC · local homepage review'
        label.style.cssText =
          'position:fixed;bottom:6px;left:6px;z-index:2147483647;background:#082f49;color:white;padding:5px 8px;font:11px monospace;pointer-events:none'
        document.body.append(label)
      })
      await page.screenshot({ path: `${output}/${name}.png`, fullPage: true })
      const primary = home.locator('.lmm-intro-actions a[href="/ssmcp"]')
      await primary.focus()
      await primary.press('Enter')
      await page.waitForURL('**/ssmcp')
      await page.locator('#traffic-settings').waitFor()
      assert.deepEqual(errors, [], `${name}: browser exceptions`)
      results.push({ name, width, height, theme, language, ...metrics, errors })
    } catch (error) {
      results.push({ name, failure: String(error), errors })
      await page.screenshot({ path: `${output}/${name}-failure.png` })
    } finally {
      await context.close()
    }
  }
  await writeFile(`${output}/results.json`, JSON.stringify(results, null, 2))
  const failures = results.filter((result) => result.failure)
  console.log(JSON.stringify({ results }))
  assert.deepEqual(failures, [], 'Homepage browser review failed')
} finally {
  await browser.close()
}
