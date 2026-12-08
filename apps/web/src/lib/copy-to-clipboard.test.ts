/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { after, test } from 'node:test'

import { Window } from 'happy-dom'

import { copyToClipboard } from './copy-to-clipboard'

const dom = new Window({ url: 'http://localhost/' })
for (const key of ['window', 'document', 'navigator', 'HTMLElement'] as const) {
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: dom[key],
  })
}
Object.defineProperty(navigator, 'clipboard', {
  configurable: true,
  value: undefined,
})
after(() => dom.close())

test('fallback copying preserves keyboard focus and selection on success or failure', async () => {
  for (const outcome of ['copied', 'denied', 'throws'] as const) {
    const button = document.createElement('button')
    button.textContent = 'Copy'
    const paragraph = document.createElement('p')
    paragraph.textContent = 'Selected reference'
    document.body.append(button, paragraph)
    button.focus()
    const selection = window.getSelection()
    assert.ok(selection)
    const range = document.createRange()
    range.selectNodeContents(paragraph)
    selection.removeAllRanges()
    selection.addRange(range)
    Object.defineProperty(document, 'execCommand', {
      configurable: true,
      value: (command: string) => {
        assert.equal(command, 'copy')
        assert.equal(document.activeElement?.tagName, 'TEXTAREA')
        if (outcome === 'throws') throw new Error('Clipboard unavailable')
        return outcome === 'copied'
      },
    })

    assert.equal(await copyToClipboard('Copy fixture'), outcome === 'copied')
    assert.equal(document.activeElement, button)
    assert.equal(selection.toString(), 'Selected reference')
    assert.equal(document.querySelector('textarea'), null)
    button.remove()
    paragraph.remove()
    selection.removeAllRanges()
  }
})
