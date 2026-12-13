/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright')
const origin = 'http://127.0.0.1:4174'
const pages = 'https://lightjunction.github.io'
const id = '00000000-0000-4000-8000-000000000001'
const commentId = '00000000-0000-4000-8000-000000000002'
const commit = 'https://github.com/LIghtJUNction/gitforum/commit/'
const entry = {
  id,
  title: 'An example discussion',
  author: 'forum-user',
  created_at: '2026-12-08T00:00:00Z',
  likes: 0,
  comment_count: 21,
  commit_sha: 'a'.repeat(40),
}
const now = Math.floor(Date.now() / 1000)
const bundle = {
  access_token: 'synthetic-forum-browser-access',
  token_type: 'Bearer',
  access_expires_at: now + 3600,
  user: { id: 17, username: 'forum-user', role: 1 },
  session: {
    sid: 'forum-browser',
    current: true,
    login_method: 'test',
    ip: '127.0.0.1',
    user_agent: 'chromium',
    created_at: now,
    last_active_at: now,
    expires_at: now + 3600,
  },
}
const browser = await chromium.launch({
  headless: true,
  ...(process.env.CHROMIUM_EXECUTABLE_PATH
    ? { executablePath: process.env.CHROMIUM_EXECUTABLE_PATH }
    : {}),
})
try {
  const context = await browser.newContext({ reducedMotion: 'reduce' })
  await context.addInitScript(() => {
    Object.defineProperty(navigator, 'share', {
      value: undefined,
      configurable: true,
    })
    Object.defineProperty(navigator, 'clipboard', {
      value: {
        writeText: async (url) => {
          window.copied = url
        },
      },
    })
    localStorage.setItem('i18nextLng', 'en')
    localStorage.setItem('lmm:source-consent:v2', 'no')
  })
  const writes = []
  let mayModerate = false
  let revision = '1'.repeat(40)
  let state = 'open'
  let target
  let liked = false
  let failRead = true
  let loseReceipt = false
  await context.route('**/*', (route) => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin === pages) {
      assert.equal(request.headers().authorization, undefined)
      const data =
        url.pathname === '/gitforum/index.json'
          ? { schema: 1, page: 1, pages: 1, posts: [entry] }
          : url.pathname === `/gitforum/posts/${id}/comments/2.json`
            ? {
                schema: 1,
                post: id,
                page: 2,
                pages: 2,
                comments: [
                  {
                    id: commentId,
                    author: 'Reader',
                    created_at: entry.created_at,
                    body: 'Second page reply',
                    commit_sha: 'c'.repeat(40),
                  },
                ],
              }
            : {
                schema: 1,
                ...entry,
                body: [
                  '**Rendered Markdown**',
                  '',
                  '```python',
                  'print(1)',
                  '```',
                  '',
                  '### Table after code',
                  '',
                  '| A | B | C |',
                  '| :--- | :---: | ---: |',
                  '| one | two | three |',
                  '',
                  'Inline $E = mc^2$',
                  '',
                  'Prices: $5 and $10',
                  '',
                  '$$',
                  '\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}',
                  '$$',
                  '',
                  '```math',
                  Array.from({ length: 24 }, () => '\\frac{n+1}{n}').join(
                    ' + '
                  ),
                  '```',
                  '',
                  '<span style="color:red">Unstyled public text</span>',
                ].join('\n'),
                comment_pages: 2,
                comments: [
                  {
                    id: '00000000-0000-4000-8000-000000000003',
                    author: 'Reader',
                    created_at: entry.created_at,
                    body: 'Older reply',
                  },
                ],
              }
      return route.fulfill({
        json: data,
        headers: { 'access-control-allow-origin': '*' },
      })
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
        return send({
          handle: bundle.user.username,
          needs_setup: false,
          next_change_at: null,
        })
      case '/api/notice':
        return send('')
      case '/api/gitforum/context':
        if (url.searchParams.has('post') && failRead) {
          return route.fulfill({ status: 503, json: { success: false } })
        }
        return send({
          site_url: `${pages}/gitforum/`,
          repository_url: 'https://github.com/LIghtJUNction/gitforum',
          author: { id: 'a'.repeat(64), name: 'forum-user' },
          can_moderate: mayModerate,
          ...(url.searchParams.has('post') && {
            post: {
              id,
              title: entry.title,
              status: state,
              duplicate_of: target,
              version: revision,
            },
            liked,
          }),
        })
      default:
        if (url.pathname.startsWith('/api/gitforum/posts')) {
          writes.push({
            path: url.pathname,
            method: request.method(),
            body: request.postDataJSON(),
          })
          if (
            url.pathname.endsWith('/status') ||
            request.method() === 'DELETE'
          ) {
            const body = request.postDataJSON()
            if (!mayModerate || body.version !== revision) {
              return route.fulfill({ status: 409, json: { success: false } })
            }
            state = body.status ?? 'deleted'
            target = body.duplicate_of
            revision = writes.length.toString(16).padStart(40, '0')
          }
          if (url.pathname.endsWith('/like')) {
            liked = request.postDataJSON().liked
            if (loseReceipt) {
              loseReceipt = false
              return route.fulfill({ status: 502, json: { success: false } })
            }
          }
          return send({
            path: 'example.md',
            content_url:
              'https://github.com/example/forum/blob/main/example.md',
            blob_sha: revision,
            replayed: false,
            published: false,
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
    if (
      url.pathname.startsWith('/api/') ||
      url.origin === pages ||
      response.status() >= 400
    ) {
      requests.push([url.pathname, response.status()])
    }
  })
  page.setDefaultTimeout(15_000)
  await page.goto(`${origin}/forum`)
  const sharePost = page.getByRole('button', {
    name: 'Share post',
    exact: true,
  })
  const original = page.getByRole('link', {
    name: 'View original commit',
    exact: true,
  })
  await sharePost.click()
  assert.equal(
    await page.evaluate(() => window.copied),
    `${origin}/forum?post=${id}`
  )
  assert.equal(await original.getAttribute('href'), commit + 'a'.repeat(40))
  try {
    await page.getByRole('link', { name: /An example discussion/ }).click()
  } catch (error) {
    console.error({
      url: page.url(),
      browserErrors,
      requests,
      text: (await page.locator('body').innerText()).slice(0, 1400),
    })
    throw error
  }
  await page.getByText('Rendered Markdown', { exact: true }).waitFor()
  await page.setViewportSize({ width: 390, height: 844 })
  await page
    .locator('article pre > code')
    .filter({ hasText: 'print(1)' })
    .waitFor()
  await page.getByRole('heading', { name: 'Table after code' }).waitFor()
  await page.getByRole('table').getByRole('cell', { name: 'two' }).waitFor()
  await page.getByText('Prices: $5 and $10', { exact: true }).waitFor()
  assert.equal(await page.locator('article math').count(), 3)
  assert.equal(await page.locator('article .katex-html').count(), 0)
  assert.equal(await page.locator('article math[display=block]').count(), 2)
  const mathLayout = await page
    .locator('article')
    .filter({ has: page.getByText('Rendered Markdown', { exact: true }) })
    .evaluate((article) => {
      const inline = article.querySelector('math msup')
      const [base, exponent] = [...inline.children].map((node) =>
        node.getBoundingClientRect()
      )
      const displays = [
        ...article.querySelectorAll('.markdown-math-display'),
      ].map((box) => {
        const rect = box.getBoundingClientRect()
        const math = box.querySelector('math').getBoundingClientRect()
        return {
          visible:
            math.height > 0 &&
            math.top >= rect.top &&
            math.bottom <= rect.bottom + 1,
          scrollsHorizontally: box.scrollWidth > box.clientWidth,
        }
      })
      return {
        exponentRaised: exponent.bottom < base.bottom,
        displays,
        tableAlign: [...article.querySelectorAll('th')].map(
          (cell) => getComputedStyle(cell).textAlign
        ),
        publicStyle: [...article.querySelectorAll('span')]
          .find((node) => node.textContent === 'Unstyled public text')
          ?.getAttribute('style'),
      }
    })
  assert.equal(mathLayout.exponentRaised, true)
  assert.deepEqual(mathLayout.displays, [
    { visible: true, scrollsHorizontally: false },
    { visible: true, scrollsHorizontally: true },
  ])
  assert.deepEqual(mathLayout.tableAlign, ['left', 'center', 'right'])
  assert.equal(mathLayout.publicStyle, null)
  const thread = page.url()
  assert.match(thread, /\bpost=/)
  assert.equal(await page.locator('iframe').count(), 0)
  await sharePost.click()
  assert.equal(await original.count(), 1)
  assert.equal(await original.getAttribute('href'), commit + 'a'.repeat(40))
  assert.equal(
    await page.evaluate(() => window.copied),
    `${origin}/forum?post=${id}`
  )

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
  assert.deepEqual(
    writes.map(({ body }) => body),
    [{ liked: true }, { liked: false }]
  )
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

  assert.deepEqual(
    writes.map(({ method, path }) => [method, path]),
    [
      ['PUT', `/api/gitforum/posts/${id}/like`],
      ['PUT', `/api/gitforum/posts/${id}/like`],
      ['POST', `/api/gitforum/posts/${id}/comments`],
      ['POST', '/api/gitforum/posts'],
    ]
  )
  assert.equal(writes[2].body.body, 'A test comment')
  assert.equal(writes[3].body.title, 'A test post')
  await page.setViewportSize({ width: 390, height: 844 })
  await page.getByRole('link', { name: 'Next', exact: true }).click()
  const reply = page.locator(`#comment-${commentId}`)
  await reply.waitFor()
  assert.equal(
    await reply.getByRole('link').getAttribute('href'),
    commit + 'c'.repeat(40)
  )
  const shareComment = reply.getByRole('button', { name: 'Share comment' })
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'share', {
      value: async ({ url }) => {
        window.shared = url
      },
    })
  })
  await shareComment.click()
  const shared = await page.evaluate(() => window.shared)
  assert.equal(
    shared,
    `${origin}/forum?post=${id}&comment=${commentId}&commentPage=2`
  )
  await page.goto(shared)
  await page
    .locator(`#comment-${commentId}[aria-current="true"]:focus`)
    .waitFor()
  assert.ok(
    await reply.evaluate((el) => {
      const box = el.getBoundingClientRect()
      return (
        box.top >= 0 &&
        box.bottom <= innerHeight &&
        document.documentElement.scrollWidth <= innerWidth
      )
    })
  )
  assert.equal(writes.length, 4)
  const manage = page.getByRole('button', { name: 'Manage post', exact: true })
  await like.waitFor()
  assert.equal(await manage.count(), 0)
  mayModerate = true
  await page.goto(thread)
  const choose = async (name) => {
    await manage.click()
    await page.getByRole('menuitem', { name, exact: true }).click()
  }
  const status = (name) =>
    page.locator('article').getByText(name, { exact: true }).first().waitFor()
  await choose('Close as completed')
  await status('Completed')
  assert.equal(state, 'completed')
  await page.getByRole('link', { name: 'Read forum', exact: true }).click()
  await page
    .getByRole('link', { name: /An example discussion/ })
    .getByText('Completed', { exact: true })
    .waitFor()
  await page.getByRole('link', { name: /An example discussion/ }).click()
  await choose('Reopen post')
  await status('Open')
  await choose('Close as duplicate')
  const input = dialog.getByRole('textbox')
  await input.fill(id)
  const confirmDuplicate = dialog.getByRole('button', {
    name: 'Close as duplicate',
    exact: true,
  })
  assert.ok(await confirmDuplicate.isDisabled())
  const originalID = '00000000-0000-4000-8000-000000000004'
  await input.fill(`${origin}/forum?post=${originalID}`)
  await confirmDuplicate.click()
  await status('Duplicate')
  const href = await page
    .getByRole('link', { name: 'View original post' })
    .getAttribute('href')
  assert.equal(new URL(href, origin).searchParams.get('post'), originalID)
  assert.equal(target, originalID)
  await choose('Reopen post')
  await status('Open')
  assert.equal(
    await page.getByRole('link', { name: 'View original post' }).count(),
    0
  )
  await choose('Close post')
  await status('Closed')
  await choose('Delete post')
  await dialog.getByRole('button', { name: 'Cancel', exact: true }).click()
  assert.equal(state, 'closed')
  const lastVersion = revision
  await choose('Delete post')
  await dialog.getByRole('button', { name: 'Delete post', exact: true }).click()
  await page.getByText('No discussions yet', { exact: true }).waitFor()
  assert.equal(state, 'deleted')
  assert.deepEqual(
    writes
      .slice(4, -1)
      .map(({ method, path, body }) => [method, path, body.status]),
    ['completed', 'open', 'duplicate', 'open', 'closed'].map((value) => [
      'PUT',
      `/api/gitforum/posts/${id}/status`,
      value,
    ])
  )
  assert.deepEqual(writes.at(-1), {
    method: 'DELETE',
    path: `/api/gitforum/posts/${id}`,
    body: { version: lastVersion },
  })
  assert.ok(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth
    )
  )
  console.log(
    'Mobile moderator permissions, completed, duplicate, original link, reopen, close and confirmed deletion passed'
  )
  assert.deepEqual(browserErrors, [])
  console.log(
    'Post and comment sharing, original commits and paginated mobile deep link passed'
  )
  console.log(
    'Forum read retry, like, revisit, lost unlike receipt, comment and post passed'
  )
} finally {
  await browser.close()
}
