/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright')
const origin = 'http://127.0.0.1:4174'
const pages = 'https://lightjunction.github.io'
const id = '00000000-0000-4000-8000-000000000001'
const entry = {
  id, title: 'An example discussion', author: 'forum-user',
  created_at: '2026-12-08T00:00:00Z', likes: 0, comment_count: 0,
}
const now = Math.floor(Date.now() / 1000)
const bundle = {
  access_token: 'synthetic-forum-browser-access',
  token_type: 'Bearer',
  access_expires_at: now + 3600,
  user: { id: 17, username: 'forum-user', role: 1 },
  session: { sid: 'forum-browser', current: true, login_method: 'test',
    ip: '127.0.0.1', user_agent: 'chromium', created_at: now, last_active_at: now,
    expires_at: now + 3600 },
}
const browser = await chromium.launch({ headless: true })
try {
  const context = await browser.newContext({ reducedMotion: 'reduce' })
  await context.addInitScript(() => {
    localStorage.setItem('i18nextLng', 'en')
    localStorage.setItem('lmm:source-consent:v2', 'no')
  })
  const writes = []
  let liked = false
  let failRead = true
  let loseReceipt = false
  await context.route('**/*', (route) => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin === pages) {
      assert.equal(request.headers().authorization, undefined)
      const data = url.pathname === '/gitforum/index.json'
        ? { schema: 1, page: 1, pages: 1, posts: [entry] }
        : { schema: 1, ...entry, body: '**Rendered Markdown**', comment_pages: 1, comments: [] }
      return route.fulfill({ json: data, headers: { 'access-control-allow-origin': '*' } })
    }
    if (url.origin !== origin) return route.abort('blockedbyclient')
    if (!url.pathname.startsWith('/api/')) return route.continue()
    const send = (data) => route.fulfill({ json: { success: true, data } })
    switch (url.pathname) {
      case '/api/setup':
        return send({ status: true })
      case '/api/status':
        return send({ system_name: 'LMM API' })
      case '/api/user/auth/refresh':
        return send(bundle)
      case '/api/user/self':
        return send(bundle.user)
      case '/api/user/self/announcements':
        return send([])
      case '/api/user/self/handle':
        return send({ handle: bundle.user.username, needs_setup: false, next_change_at: null })
      case '/api/notice':
        return send('')
      case '/api/gitforum/context':
        if (url.searchParams.has('post') && failRead) {
          return route.fulfill({ status: 503, json: { success: false } })
        }
        return send({
          site_url: pages + '/gitforum/',
          repository_url: 'https://github.com/LIghtJUNction/gitforum',
          author: { id: 'a'.repeat(64), name: 'forum-user' },
          ...(url.searchParams.has('post') && { post: { id, title: entry.title }, liked }),
        })
      default:
        if (url.pathname.startsWith('/api/gitforum/posts')) {
          writes.push({ path: url.pathname, method: request.method(), body: request.postDataJSON() })
          if (url.pathname.endsWith('/like')) {
            liked = request.postDataJSON().liked
            if (loseReceipt) {
              loseReceipt = false
              return route.fulfill({ status: 502, json: { success: false } })
            }
          }
          return send({
            path: 'example.md', content_url: 'https://github.com/example/forum/blob/main/example.md',
            blob_sha: 'b'.repeat(40), replayed: false, published: false,
          })
        }
        return send({})
    }
  })

  const page = await context.newPage()
  const browserErrors = []
  const requests = []
  page.on('pageerror', (error) => browserErrors.push(error.message))
  page.on('response', (response) => {
    const url = new URL(response.url())
    if (url.pathname.startsWith('/api/') || url.origin === pages || response.status() >= 400) {
      requests.push([url.pathname, response.status()])
    }
  })
  page.setDefaultTimeout(15_000)
  await page.goto(origin + '/forum')
  try {
    await page.getByRole('link', { name: /An example discussion/ }).click()
  } catch (error) {
    console.error({ url: page.url(), browserErrors, requests, text: (await page.locator('body').innerText()).slice(0, 1400) })
    throw error
  }
  await page.getByText('Rendered Markdown', { exact: true }).waitFor()
  const thread = page.url()
  assert.match(thread, /\bpost=/)
  assert.equal(await page.locator('iframe').count(), 0)

  const retry = page.getByRole('button', { name: 'Retry', exact: true })
  await retry.waitFor()
  assert.equal(writes.length, 0)
  failRead = false
  await retry.click()
  const like = page.getByRole('button', { name: 'Like · 0', exact: true })
  const unlike = page.getByRole('button', { name: 'Unlike · 1', exact: true })
  await like.waitFor()
  assert.equal(writes.length, 0)
  await like.click()
  await unlike.waitFor()
  await page.getByRole('link', { name: 'Read forum', exact: true }).click()
  await page.getByRole('link', { name: /An example discussion/ }).click()
  await unlike.waitFor()
  loseReceipt = true
  await unlike.click()
  await like.waitFor()
  assert.equal(liked, false)
  assert.deepEqual(writes.map(({ body }) => body), [{ liked: true }, { liked: false }])
  assert.equal(page.url(), thread)

  await page.getByRole('button', { name: 'Comment', exact: true }).click()
  let dialog = page.getByRole('dialog')
  await dialog.getByLabel('Markdown text').fill('A test comment')
  await dialog.getByRole('button', { name: 'Submit comment' }).click()
  await dialog.getByText(/Submitted/).waitFor()
  await dialog.getByRole('button', { name: 'Close' }).click()
  assert.equal(page.url(), thread)

  await page.getByRole('button', { name: 'New post', exact: true }).click()
  dialog = page.getByRole('dialog')
  await dialog.getByLabel('Title', { exact: true }).fill('A test post')
  await dialog.getByLabel('Markdown text').fill('A test body')
  await dialog.getByRole('button', { name: 'Submit post' }).click()
  await dialog.getByText(/Submitted/).waitFor()
  await dialog.getByRole('button', { name: 'Close' }).click()
  assert.equal(page.url(), thread)
  await page.getByRole('heading', { name: entry.title }).waitFor()

  assert.deepEqual(writes.map(({ method, path }) => [method, path]), [
    ['PUT', `/api/gitforum/posts/${id}/like`],
    ['PUT', `/api/gitforum/posts/${id}/like`],
    ['POST', `/api/gitforum/posts/${id}/comments`],
    ['POST', '/api/gitforum/posts'],
  ])
  assert.equal(writes[2].body.body, 'A test comment')
  assert.equal(writes[3].body.title, 'A test post')
  console.log('Forum read retry, like, revisit, lost unlike receipt, comment and post passed')
} finally {
  await browser.close()
}
