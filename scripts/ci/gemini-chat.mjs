// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { GoogleGenAI } from '@google/genai'

const { origin, key } = JSON.parse(readFileSync(0, 'utf8'))
assert.equal(new URL(origin).hostname, '127.0.0.1')
assert.equal(new URL(origin).protocol, 'http:')
const genai = new GoogleGenAI({
  apiKey: key,
  httpOptions: { baseUrl: origin, apiVersion: 'v1beta', timeout: 10000 },
})
const chat = genai.chats.create({
  model: 'native-model',
  config: { maxOutputTokens: 20 },
})
const turns = 8
const prompts = Array.from({ length: turns }, (_, i) =>
  i === 0 ? 'hello' : `sdk-turn-${i} 继续处理代码与上下文🚀`)
for (const [i, message] of prompts.entries()) {
  let visible = ''
  let last
  let stops = 0
  if (i % 2 === 0) {
    for await (const chunk of await chat.sendMessageStream({ message })) {
      visible += chunk.text ?? ''
      if (chunk.candidates?.[0]?.finishReason === 'STOP') stops++
      last = chunk
    }
  } else {
    last = await chat.sendMessage({ message })
    visible = last.text ?? ''
    if (last.candidates?.[0]?.finishReason === 'STOP') stops++
  }
  assert.equal(visible, 'native answer')
  assert.equal(stops, 1)
  assert.equal(last?.usageMetadata?.promptTokenCount, 10)
  assert.equal(last?.usageMetadata?.totalTokenCount, 30)
  // SDKs can represent a streamed answer as one or multiple model contents.
  // Check the curated history after every call, not just the final answer.
  const retained = []
  for (const content of chat.getHistory(true)) {
    const text = content.parts.map(part => part.text ?? '').join('')
    if (content.role === 'user') retained.push({ user: text, answer: '' })
    else {
      assert.equal(content.role, 'model')
      assert.ok(retained.length)
      retained.at(-1).answer += text
    }
  }
  assert.deepEqual(retained, prompts.slice(0, i + 1).map(user => ({
    user, answer: 'native answer',
  })))
}
