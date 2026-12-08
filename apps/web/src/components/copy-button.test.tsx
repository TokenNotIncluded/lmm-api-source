/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { after, test } from 'node:test'

import { Window } from 'happy-dom'

const dom = new Window({ url: 'https://console.example.test/' })
dom.document.write('<!doctype html><html><body></body></html>')
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'HTMLButtonElement',
  'HTMLInputElement',
  'HTMLTextAreaElement',
  'Element',
  'Node',
  'Event',
  'MouseEvent',
  'PointerEvent',
  'MutationObserver',
  'ResizeObserver',
  'requestAnimationFrame',
  'cancelAnimationFrame',
  'getComputedStyle',
] as const) {
  Object.defineProperty(globalThis, key, {
    configurable: true,
    value: dom[key],
  })
}
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })

const { act } = await import('react')
const { createRoot } = await import('react-dom/client')
const { createInstance } = await import('i18next')
const { I18nextProvider, initReactI18next } = await import('react-i18next')
const { Toaster, toast } = await import('sonner')
const { CopyButton } = await import('./copy-button')
const i18n = createInstance()
await i18n
  .use(initReactI18next)
  .init({ lng: 'en', resources: { en: { translation: {} } } })
after(() => dom.close())

function Fixture({ value }: { value: string }) {
  return (
    <I18nextProvider i18n={i18n}>
      <CopyButton value={value} />
      <Toaster duration={Infinity} />
    </I18nextProvider>
  )
}

test('copy feedback retains focus, reports denial and permits retry without announcing the value', async () => {
  const value = 'synthetic-private-copy-fixture'
  const container = document.body.appendChild(document.createElement('div'))
  const root = createRoot(container)
  const writes: string[] = []
  let finishCopy: (() => void) | undefined
  let write = () =>
    new Promise<void>((resolve) => {
      finishCopy = resolve
    })
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: {
      writeText: (text: string) => {
        writes.push(text)
        return write()
      },
    },
  })
  let fallbackCalls = 0
  Object.defineProperty(document, 'execCommand', {
    configurable: true,
    value: (command: string) => {
      assert.equal(command, 'copy')
      fallbackCalls += 1
      return false
    },
  })

  try {
    await act(async () => root.render(<Fixture value={value} />))
    const button = container.querySelector('button')
    const status = container.querySelector('[role="status"]')
    assert.ok(button && status)
    button.focus()
    await act(async () => button.click())
    assert.deepEqual(writes, [value])
    assert.equal(button.disabled, false)
    assert.equal(button.getAttribute('aria-busy'), 'true')
    assert.equal(button.getAttribute('aria-disabled'), 'true')
    assert.equal(document.activeElement, button)
    assert.equal(status.textContent, 'Copying...')
    assert.ok(!container.innerHTML.includes(value))

    await act(async () => button.click())
    assert.equal(writes.length, 1)
    const complete = finishCopy
    assert.ok(complete)
    await act(async () => complete())
    assert.equal(button.getAttribute('aria-label'), 'Copied')
    assert.equal(status.textContent, 'Copied')
    assert.notEqual(button.getAttribute('aria-busy'), 'true')
    assert.equal(document.activeElement, button)
    assert.ok(!container.innerHTML.includes(value))

    write = () =>
      Promise.reject(
        new DOMException('Clipboard permission denied', 'NotAllowedError')
      )
    await act(async () => button.click())
    // Sonner delivers its state update on the next timer turn.
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0))
    })
    const errorToast = container.querySelector(
      '[data-sonner-toast][data-type="error"]'
    )
    assert.ok(errorToast)
    assert.match(errorToast.textContent ?? '', /Failed to copy to clipboard/)
    assert.equal(
      button.getAttribute('aria-label'),
      'Failed to copy to clipboard'
    )
    assert.notEqual(button.getAttribute('aria-busy'), 'true')
    assert.notEqual(button.getAttribute('aria-disabled'), 'true')
    assert.equal(fallbackCalls, 1)
    assert.equal(document.activeElement, button)
    assert.ok(!container.innerHTML.includes(value))
    assert.equal(document.querySelector('textarea'), null)

    write = () => Promise.resolve()
    await act(async () => button.click())
    assert.equal(writes.length, 3)
    assert.equal(button.getAttribute('aria-label'), 'Copied')
    assert.equal(status.textContent, 'Copied')
    assert.equal(document.activeElement, button)
    assert.ok(!container.innerHTML.includes(value))

    await act(async () =>
      root.render(<Fixture value='another-private-copy-fixture' />)
    )
    assert.equal(button.getAttribute('aria-label'), 'Copy to clipboard')
    assert.equal(status.textContent, '')
    await act(async () => root.render(<Fixture value='' />))
    assert.equal(button.disabled, true)
    await act(async () => button.click())
    assert.equal(writes.length, 3)
  } finally {
    await act(async () => {
      toast.dismiss()
      root.unmount()
    })
    container.remove()
  }
})
