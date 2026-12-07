/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { describe, test } from 'node:test'

import {
  bodyBytes,
  createSubmission,
  failedForumAttempt,
  forumPostLink,
  ForumSessionChanged,
  httpsLink,
  inForumScope,
  MAX_BODY_BYTES,
  parseForumEmbedAction,
  parseForumSearch,
  type ForumScope,
  type ForumAttempt,
} from './model.js'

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
    ])
      assert.equal(parseForumSearch(input).invalid, true)
  })

  test('accepts only addressed messages with a valid action and destination', () => {
    const message = { type: 'gitforum:action', capability: 'mount-id', action: 'like', post }
    assert.deepEqual(parseForumEmbedAction(message, 'mount-id'), { action: 'like', post })
    assert.equal(parseForumEmbedAction(message, 'another-mount'), undefined)
    assert.equal(parseForumEmbedAction({ ...message, post: '../settings' }, 'mount-id'), undefined)
    assert.equal(parseForumEmbedAction({ ...message, action: undefined }, 'mount-id'), undefined)
  })

  test('retrying a comment retains its operation and original body', () => {
    let draft = '原始 **Markdown**\n\nSecond paragraph'
    const submission = createSubmission(
      { action: 'comment', post },
      operation,
      '',
      draft,
      false,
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
      true,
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
      false,
    )
    assert.deepEqual(unlike.body, { liked: false })
  })

  test('a rate-limited retry preserves an earlier uncertain write', () => {
    const submission = createSubmission(
      { action: 'comment', post },
      operation,
      '',
      'Original comment',
      false,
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
      null,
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
        false,
      ),
    )
    assert.throws(() =>
      createSubmission(
        { action: 'post' },
        operation,
        title + '😀',
        'body',
        false,
      ),
    )
    assert.throws(() =>
      createSubmission(
        { action: 'comment', post },
        operation,
        '',
        '中'.repeat(Math.ceil(MAX_BODY_BYTES / 3)),
        false,
      ),
    )
    assert.throws(() =>
      createSubmission({ action: 'post' }, operation, ' ', 'body', false),
    )
    assert.throws(() =>
      createSubmission({ action: 'post' }, operation, 'title', '\n\t ', false),
    )
  })

  test('keeps the Pages repository base path and rejects unsafe links', () => {
    assert.equal(
      forumPostLink('https://owner.github.io/gitforum', post),
      `https://owner.github.io/gitforum/posts/${post}/`,
    )
    assert.equal(
      forumPostLink('https://owner.github.io/gitforum/?secret=x#state'),
      'https://owner.github.io/gitforum/',
    )
    for (const value of [
      'javascript:alert(1)',
      'data:text/html,test',
      '//example.org',
      'https://user:pass@example.org/',
    ]) {
      assert.equal(httpsLink(value), undefined)
    }
    assert.equal(forumPostLink('https://example.org/', '../escape'), undefined)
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
        },
      ),
      ForumSessionChanged,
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
        () => response,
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
      async () => 'receipt',
    )
    assert.equal(result, 'receipt')
  })
})
