/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.
*/
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

import type { TFunction } from 'i18next'

import { getProtocols } from './protocols'
import {
  buildRequestBody,
  buildRequestSnippet,
  type RequestShape,
} from './request-snippet'

test('request bodies follow each protocol', () => {
  assert.deepEqual(buildRequestBody('anthropic', 'model', 'hello'), {
    model: 'model',
    max_tokens: 512,
    messages: [{ role: 'user', content: 'hello' }],
  })
  assert.deepEqual(buildRequestBody('gemini', 'model', 'hello'), {
    contents: [{ parts: [{ text: 'hello' }] }],
    generationConfig: { maxOutputTokens: 512 },
  })
  assert.deepEqual(buildRequestBody('openai', 'model', 'hello'), {
    model: 'model',
    messages: [{ role: 'user', content: 'hello' }],
    max_completion_tokens: 512,
  })
})

test('cURL examples preserve apostrophes and shell syntax as literal prompt text', () => {
  const body = buildRequestBody(
    'openai',
    'model',
    'It\'s a test: $(exit 9), `exit 8`, "你好"'
  )
  const url = 'https://example.test/v1/chat/completions'
  const snippet = buildRequestSnippet('curl', url, body)
  const args = execFileSync(
    'sh',
    ['-c', `curl() { printf '%s\\n' "$@"; }\n${snippet}`],
    {
      encoding: 'utf8',
      env: { LMM_API_KEY: 'test-placeholder' },
    }
  )
    .trim()
    .split('\n')
  assert.equal(args[0], url)
  assert.equal(args[2], 'Authorization: Bearer test-placeholder')
  assert.deepEqual(JSON.parse(args.at(-1) ?? ''), body)
})

test('Responses samples preserve literal model and input with only the environment placeholder', async () => {
  const url = 'https://example.test/gateway/v1/responses'
  const model = "family/it's-model"
  const input = 'It\'s "quoted"\n你好 \\ ${name} `literal` $LMM_API_KEY'
  const body = buildRequestBody('responses', model, input)
  assert.deepEqual(body, { model, input, max_output_tokens: 512 })
  await assertSnippetWire(url, body)
})

async function assertSnippetWire(url: string, body: Record<string, unknown>) {
  const env = { LMM_API_KEY: 'test-placeholder' }
  const authorization = `Bearer ${env.LMM_API_KEY}`
  const curl = buildRequestSnippet('curl', url, body)
  const args = execFileSync(
    'sh',
    ['-c', `curl() { printf '%s\\n' "$@"; }\n${curl}`],
    { encoding: 'utf8', env }
  )
    .trim()
    .split('\n')
  assert.equal(args[0], url)
  assert.ok(args.includes(`Authorization: ${authorization}`))
  assert.deepEqual(JSON.parse(args[args.indexOf('-d') + 1]), body)

  const js = buildRequestSnippet('javascript', url, body)
  const run = new Function(
    'fetch',
    'process',
    `return (async () => { ${js} })()`
  )
  let calls = 0
  await run(
    (address: string, init: RequestInit) => {
      calls++
      assert.equal(address, url)
      assert.equal(init.method, 'POST')
      assert.equal(
        new Headers(init.headers).get('Authorization'),
        authorization
      )
      assert.deepEqual(JSON.parse(String(init.body)), body)
      return { ok: true, json: async () => ({}) }
    },
    { env }
  )
  assert.equal(calls, 1)

  const python = buildRequestSnippet('python', url, body)
  const capture = `
import sys, types
from json import dumps
def post(url, headers, json, timeout):
    print(dumps([url, headers['Authorization'], json]))
    return types.SimpleNamespace(raise_for_status=lambda: None, json=lambda: {})
sys.modules['requests'] = types.SimpleNamespace(post=post)
exec(sys.argv[1])
`
  const result = execFileSync('python3', ['-c', capture, python], {
    encoding: 'utf8',
    env,
  })
  assert.deepEqual(JSON.parse(result), [url, authorization, body])
}

const guideFixture = JSON.parse(
  readFileSync(
    new URL(
      '../../../../../services/core/tests/fixtures/developer_request_examples.json',
      import.meta.url
    ),
    'utf8'
  )
) as {
  model: string
  prompt: string
  cases: {
    shape: RequestShape
    path: string
    body: Record<string, unknown>
  }[]
}

for (const expected of guideFixture.cases) {
  test(`developer guide wire contract: ${expected.shape}`, async () => {
    const protocol = getProtocols(((key: string) => key) as TFunction).find(
      (item) => item.shape === expected.shape
    )
    assert.ok(protocol)
    const path = protocol.path.replace(
      '{model}',
      encodeURIComponent(guideFixture.model)
    )
    assert.equal(path, expected.path)
    const body = buildRequestBody(
      expected.shape,
      guideFixture.model,
      guideFixture.prompt
    )
    assert.deepEqual(body, expected.body)
    await assertSnippetWire(`https://example.test${path}`, body)
  })
}
