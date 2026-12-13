/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { describe, test } from 'node:test'

import {
  bodyBytes,
  createSubmission,
  failedForumAttempt,
  ForumSessionChanged,
  httpsLink,
  inForumScope,
  MAX_BODY_BYTES,
  moderationRequest,
  originalPostId,
  parseForumSearch,
  repairForumCodeFence,
  type ForumScope,
  type ForumAttempt,
} from './model.js'
import {
  forumCommitUrl,
  forumShareUrl,
  parseForumBrowseSearch,
} from './read.js'

const post = '4ac2904a-2cfa-4a23-a453-69712865293e'
const operation = '91da3543-31d9-4c83-a9f3-8f218d1fca45'

describe('GitForum write intent', () => {
  test('only valid explicit comment and like links select a post action', () => {
    const newPost = parseForumSearch({})
    assert.deepEqual(newPost, { action: 'post' })
    assert.deepEqual(parseForumSearch(newPost), newPost)
    assert.deepEqual(parseForumSearch({ action: 'post' }), newPost)
    assert.deepEqual(parseForumSearch({ post, action: 'comment' }), {
      post,
      action: 'comment',
    })
    assert.deepEqual(parseForumSearch({ post, action: 'like' }), {
      post,
      action: 'like',
    })
    for (const input of [
      { post },
      { action: 'like' },
      { post, action: 'post' },
      { post: '../settings', action: 'comment' },
      { post, action: 'delete' },
      { post: [post], action: 'comment' },
    ]) {
      assert.equal(parseForumSearch(input).invalid, true)
    }
  })

  test('retrying a comment retains its operation and original body', () => {
    let draft = '原始 **Markdown**\n\nSecond paragraph'
    const submission = createSubmission(
      { action: 'comment', post },
      operation,
      '',
      draft,
      false
    )
    const firstWireBody = JSON.stringify(submission.body)
    draft = 'Changed after a network timeout'
    assert.equal(submission.path, `/api/gitforum/posts/${post}/comments`)
    assert.equal(JSON.stringify(submission.body), firstWireBody)
    assert.deepEqual(submission.body, {
      id: operation,
      body: '原始 **Markdown**\n\nSecond paragraph',
    })
    assert.notEqual('body' in submission.body && submission.body.body, draft)
  })

  test('a lost like response can retry the requested value without toggling it', () => {
    const like = createSubmission(
      { action: 'like', post },
      operation,
      '',
      '',
      true
    )
    assert.deepEqual(like, {
      method: 'put',
      path: `/api/gitforum/posts/${post}/like`,
      body: { liked: true },
    })
    assert.equal(JSON.stringify(like.body), '{"liked":true}')
    const unlike = createSubmission(
      { action: 'like', post },
      operation,
      '',
      '',
      false
    )
    assert.deepEqual(unlike.body, { liked: false })
  })

  test('a rate-limited retry preserves an earlier uncertain write', () => {
    const submission = createSubmission(
      { action: 'comment', post },
      operation,
      '',
      'Original comment',
      false
    )
    let attempt: ForumAttempt = { submission, uncertain: false }
    attempt = failedForumAttempt(attempt, true)
    // The retry receives 429 before the repository can reconcile the first PUT.
    attempt = failedForumAttempt(attempt, false)
    assert.equal(attempt?.uncertain, true)
    assert.equal(attempt?.submission, submission)
    assert.deepEqual(attempt?.submission.body, {
      id: operation,
      body: 'Original comment',
    })
    assert.equal(
      failedForumAttempt({ submission, uncertain: false }, false),
      null
    )
  })

  test('validates Unicode titles and actual UTF-8 body size', () => {
    const title = '😀'.repeat(200)
    assert.equal(bodyBytes('中'), 3)
    assert.doesNotThrow(() =>
      createSubmission(
        { action: 'post' },
        operation,
        title,
        'x'.repeat(MAX_BODY_BYTES),
        false
      )
    )
    assert.throws(() =>
      createSubmission(
        { action: 'post' },
        operation,
        `${title}😀`,
        'body',
        false
      )
    )
    assert.throws(() =>
      createSubmission(
        { action: 'comment', post },
        operation,
        '',
        '中'.repeat(Math.ceil(MAX_BODY_BYTES / 3)),
        false
      )
    )
    assert.throws(() =>
      createSubmission({ action: 'post' }, operation, ' ', 'body', false)
    )
    assert.throws(() =>
      createSubmission({ action: 'post' }, operation, 'title', '\n\t ', false)
    )
  })

  test('rejects unsafe links', () => {
    for (const value of [
      'javascript:alert(1)',
      'data:text/html,test',
      '//example.org',
      'https://user:pass@example.org/',
    ]) {
      assert.equal(httpsLink(value), undefined)
    }
  })
})

describe('GitForum session boundary', () => {
  const scope: ForumScope = { userId: 7, sessionId: 'original-login' }

  test('rejects a stale account before sending any request', async () => {
    let sent = false
    await assert.rejects(
      inForumScope(
        scope,
        () => ({ userId: 8, sessionId: 'other-login' }),
        async () => {
          sent = true
        }
      ),
      ForumSessionChanged
    )
    assert.equal(sent, false)
  })

  test('discards a late receipt after an account or login session changes', async () => {
    for (const changed of [
      { userId: 8, sessionId: 'original-login' },
      { userId: 7, sessionId: 'new-login' },
      undefined,
    ]) {
      let current: ForumScope | undefined = scope
      let finish!: (value: string) => void
      const response = new Promise<string>((resolve) => {
        finish = resolve
      })
      const request = inForumScope(
        scope,
        () => current,
        () => response
      )
      current = changed
      finish('commit receipt')
      await assert.rejects(request, ForumSessionChanged)
    }
  })

  test('allows the same login to complete after an access-token refresh', async () => {
    const result = await inForumScope(
      scope,
      () => ({ ...scope }),
      async () => 'receipt'
    )
    assert.equal(result, 'receipt')
  })
})

describe('GitForum permalinks', () => {
  test('share only the content IDs and the required comment page', () => {
    const origin = 'https://example.com'
    const base = `${origin}/forum?post=${post}`
    assert.equal(forumShareUrl(origin, post), base)
    assert.equal(
      forumShareUrl(origin, post, operation, 1),
      `${base}&comment=${operation}`
    )
    assert.equal(
      forumShareUrl(origin, post, operation, 2),
      `${base}&comment=${operation}&commentPage=2`
    )
    const valid = parseForumBrowseSearch({
      post,
      comment: operation,
      commentPage: 2,
    })
    assert.equal(valid.comment, operation)
    assert.equal(valid.commentPage, 2)
    assert.equal(
      parseForumBrowseSearch({ comment: operation }).comment,
      undefined
    )
    assert.equal(
      parseForumBrowseSearch({ post, comment: 'invalid' }).comment,
      undefined
    )
    assert.throws(() => forumShareUrl(origin, post, '../settings'))
  })

  test('only full commit hashes produce a direct link to the forum repository', () => {
    const sha = 'b'.repeat(40)
    assert.equal(
      forumCommitUrl(sha),
      `https://github.com/LIghtJUNction/gitforum/commit/${sha}`
    )
    for (const bad of [
      undefined,
      'abc',
      'https://example.org/',
      `${sha}/other`,
    ]) {
      assert.equal(forumCommitUrl(bad), undefined)
    }
  })
})

test('repairs only a standalone middle-dot closer in an unfinished typed fence', () => {
  const body = ['```python', 'print(1)', '···', '', '### 表格', '| A |'].join(
    '\r\n'
  )
  assert.equal(repairForumCodeFence(body), body.replace('···', '```'))
  for (const valid of [
    `${body}\r\n\`\`\``,
    body.replace('```python', '~~~python'),
    body.replace('### 表格', 'plain text'),
    body.replace('···', '...'),
    body.replace('```python', '```'),
    `${body}\r\n···\r\n\r\n### Another heading`,
  ]) {
    assert.equal(repairForumCodeFence(valid), valid)
  }
})

describe('GitForum moderation', () => {
  const version = 'b'.repeat(40)
  const path = `/api/gitforum/posts/${post}`
  const origin = 'https://example.com'

  test('accepts a different post ID or its unambiguous forum share link', () => {
    const link = forumShareUrl(origin, operation, post, 2)
    for (const input of [operation, ` ${link} `, link.slice(origin.length)]) {
      assert.equal(originalPostId(input, post, origin), operation)
    }
    for (const input of [
      post,
      forumShareUrl(origin, post),
      'bad-id',
      '',
      `${link}&post=${post}`,
      link.replace('/forum', '/elsewhere'),
      link.replace(origin, 'https://other.example.com'),
    ]) {
      assert.equal(originalPostId(input, post, origin), undefined)
    }
  })

  test('binds each intent to the observed post version and clears duplicate links on reopen', () => {
    for (const status of [
      'open',
      'completed',
      'duplicate',
      'closed',
    ] as const) {
      assert.deepEqual(moderationRequest(post, version, status), {
        method: 'put',
        path: `${path}/status`,
        body: { status, version },
      })
    }
    assert.deepEqual(
      moderationRequest(post, version, 'duplicate', operation).body,
      {
        status: 'duplicate',
        version,
        duplicate_of: operation,
      }
    )
    assert.deepEqual(moderationRequest(post, version, 'open', operation).body, {
      status: 'open',
      version,
    })
    assert.deepEqual(moderationRequest(post, version, 'delete'), {
      method: 'delete',
      path,
      body: { version },
    })
    assert.throws(() => moderationRequest(post, version, 'duplicate', post))
    assert.throws(() => moderationRequest(post, '', 'delete'))
    assert.throws(() => moderationRequest('../post', version, 'delete'))
  })
})
