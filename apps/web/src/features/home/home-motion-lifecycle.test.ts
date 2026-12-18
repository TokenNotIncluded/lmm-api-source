/*
Copyright (C) 2023-2026 QuantumNous

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program. If not, see <https://www.gnu.org/licenses/>.

For commercial licensing, please contact support@quantumnous.com
*/
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { Window } from 'happy-dom'

import { mountHomeMotion } from './home-motion'

function fixture({ graphics = true, observers = true } = {}) {
  const view = new Window({ url: 'https://example.test/' })
  const frames = new Map<number, FrameRequestCallback>()
  const paints: { elapsed: number; still: boolean; dirty: boolean }[] = []
  const plucks: [number, number][] = []
  let disposed = 0
  let renderedName = ''
  const listeners = new Set<() => void>()
  let nextFrame = 0
  let disconnected = 0
  let intersection:
    | ((entries: { isIntersecting: boolean }[]) => void)
    | undefined
  const reduced = {
    matches: false,
    addEventListener(_event: string, listener: () => void) {
      listeners.add(listener)
    },
    removeEventListener(_event: string, listener: () => void) {
      listeners.delete(listener)
    },
  }
  Object.defineProperty(view, 'matchMedia', {
    value: (query: string) =>
      query.includes('prefers-reduced-motion')
        ? reduced
        : { matches: true, addEventListener() {}, removeEventListener() {} },
  })
  Object.defineProperty(view.document, 'hidden', {
    configurable: true,
    value: false,
  })
  Object.defineProperty(view, 'IntersectionObserver', {
    configurable: true,
    value: observers
      ? class {
          constructor(callback: typeof intersection) {
            intersection = callback
          }
          observe() {}
          disconnect() {
            disconnected += 1
          }
        }
      : undefined,
  })
  Object.defineProperty(view, 'ResizeObserver', {
    value: observers
      ? class {
          observe() {}
          disconnect() {
            disconnected += 1
          }
        }
      : undefined,
  })
  const globals = {
    window: view,
    document: view.document,
    navigator: view.navigator,
    Element: view.Element,
    HTMLElement: view.HTMLElement,
    HTMLCanvasElement: view.HTMLCanvasElement,
    PointerEvent: view.PointerEvent,
    getComputedStyle: view.getComputedStyle.bind(view),
    requestAnimationFrame: (callback: FrameRequestCallback) => {
      frames.set(++nextFrame, callback)
      return nextFrame
    },
    cancelAnimationFrame: (id: number) => {
      frames.delete(id)
    },
  }
  const previous = new Map<string, PropertyDescriptor | undefined>()
  for (const [key, value] of Object.entries(globals)) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key))
    Object.defineProperty(globalThis, key, { configurable: true, value })
  }
  view.document.body.innerHTML = `<header><a data-account-action href="/sign-in">Sign in</a></header>
    <main class="lmm-home">
      <div data-cinema>
        <h1 id="lmm-home-title">Community API</h1>
        <canvas data-tide></canvas>
        <button data-motion-toggle hidden><span data-play-label>Resume</span><span data-pause-label>Pause</span></button>
      </div>
    </main>`
  const fixtureRoot = view.document.querySelector('main')
  assert.ok(fixtureRoot)
  // Cross happy-dom's structural DOM types once at the browser fixture boundary.
  const root = fixtureRoot as unknown as HTMLElement
  const canvas = root.querySelector<HTMLCanvasElement>('canvas[data-tide]')
  assert.ok(canvas)
  Object.defineProperty(canvas, 'getBoundingClientRect', {
    value: () => ({
      top: 80,
      bottom: 380,
      left: 20,
      right: 420,
      width: 400,
      height: 300,
    }),
  })
  let cleanup: (() => void) | undefined
  let now = 0
  const resize = (width: number, height: number) => {
    Object.defineProperty(view, 'innerWidth', {
      configurable: true,
      value: width,
    })
    Object.defineProperty(view, 'innerHeight', {
      configurable: true,
      value: height,
    })
    view.dispatchEvent(new view.Event('resize'))
  }
  resize(1440, 900)
  return {
    root,
    view,
    frames,
    plucks,
    get disposed() {
      return disposed
    },
    get renderedName() {
      return renderedName
    },
    paints,
    resize,
    get disconnected() {
      return disconnected
    },
    get preferenceListeners() {
      return listeners.size
    },
    mount() {
      cleanup = mountHomeMotion(root, (target, name, refresh) => {
        if (target !== canvas || !graphics) return null
        renderedName = name
        // The real renderer requests a paint synchronously while mounting.
        refresh()
        return {
          draw(elapsed: number, still: boolean, dirty: boolean) {
            paints.push({ elapsed, still, dirty })
          },
          pluck(x: number, y: number) {
            plucks.push([x, y])
          },
          dispose() {
            disposed += 1
          },
        }
      })
    },
    press(selector = '[data-tide]', isPrimary = true, button = 0) {
      const target = view.document.querySelector(selector)
      assert.ok(target)
      target.dispatchEvent(
        new view.PointerEvent('pointerdown', {
          bubbles: true,
          clientX: 157,
          clientY: 251,
          isPrimary,
          button,
          pointerType: 'touch',
        })
      )
    },
    visible(value: boolean) {
      intersection?.([{ isIntersecting: value }])
    },
    hidden(value: boolean) {
      Object.defineProperty(view.document, 'hidden', {
        configurable: true,
        value,
      })
      view.document.dispatchEvent(new view.Event('visibilitychange'))
    },
    reduce(value: boolean) {
      reduced.matches = value
      for (const listener of listeners) listener()
    },
    tick() {
      now += 80
      const pending = [...frames.values()]
      frames.clear()
      for (const callback of pending) callback(now)
    },
    stop() {
      cleanup?.()
      cleanup = undefined
    },
    close() {
      cleanup?.()
      view.close()
      for (const [key, descriptor] of previous) {
        if (descriptor) Object.defineProperty(globalThis, key, descriptor)
        else Reflect.deleteProperty(globalThis, key)
      }
    },
  }
}

test('the tide paints with one owned loop, suspends offscreen and resumes when visible', () => {
  const page = fixture()
  try {
    page.mount()
    page.tick()
    assert.equal(page.renderedName, 'Community API')
    assert.equal(page.paints.length, 1)
    assert.equal(page.paints[0].still, false)
    assert.equal(page.paints[0].dirty, true)
    assert.equal(page.root.dataset.motion, 'playing')
    assert.equal(page.frames.size, 1)
    page.visible(false)
    assert.equal(page.frames.size, 0)
    const painted = page.paints.length
    page.resize(1280, 900)
    page.tick()
    assert.equal(page.paints.length, painted)
    page.visible(true)
    page.tick()
    assert.equal(page.frames.size, 1)
    assert.ok(page.paints.length > painted)
  } finally {
    page.close()
  }
})

test('hidden documents release their loop and repaint after becoming visible', () => {
  const page = fixture()
  try {
    page.mount()
    page.tick()
    page.hidden(true)
    assert.equal(page.frames.size, 0)
    const painted = page.paints.length
    page.resize(1280, 900)
    page.tick()
    assert.equal(page.paints.length, painted)
    page.hidden(false)
    page.tick()
    assert.equal(page.frames.size, 1)
    assert.ok(page.paints.length > painted)
  } finally {
    page.close()
  }
})

test('pause draws a static frame and resume restores a single animation loop', () => {
  const page = fixture()
  try {
    page.mount()
    page.tick()
    const toggle = page.root.querySelector<HTMLButtonElement>(
      '[data-motion-toggle]'
    )
    assert.ok(toggle)
    toggle.click()
    page.tick()
    assert.equal(page.root.dataset.motion, 'paused')
    assert.equal(toggle.getAttribute('aria-pressed'), 'true')
    assert.equal(toggle.getAttribute('aria-label'), 'Resume')
    assert.equal(page.paints.at(-1)?.still, true)
    assert.equal(page.frames.size, 0)
    const painted = page.paints.length
    page.tick()
    assert.equal(page.paints.length, painted)
    toggle.click()
    page.tick()
    assert.equal(page.root.dataset.motion, 'playing')
    assert.equal(toggle.getAttribute('aria-pressed'), 'false')
    assert.equal(toggle.getAttribute('aria-label'), 'Pause')
    assert.equal(page.paints.at(-1)?.still, false)
    assert.equal(page.frames.size, 1)
  } finally {
    page.close()
  }
})

test('reduced motion shows the tide once and keeps the account action available', () => {
  const page = fixture()
  try {
    page.reduce(true)
    page.mount()
    page.tick()
    assert.equal(page.root.dataset.motion, 'reduced')
    assert.equal(page.frames.size, 0)
    const toggle = page.root.querySelector<HTMLButtonElement>(
      '[data-motion-toggle]'
    )
    assert.ok(toggle)
    assert.equal(toggle.hidden, true)
    assert.deepEqual(
      page.paints.map(({ still }) => still),
      [true]
    )
    assert.equal(
      page.view.document
        .querySelector('header [data-account-action]')
        ?.getAttribute('href'),
      '/sign-in'
    )
    page.reduce(false)
    page.tick()
    assert.equal(toggle.hidden, false)
    assert.equal(page.frames.size, 1)
    page.reduce(true)
    page.tick()
    assert.equal(page.frames.size, 0)
  } finally {
    page.close()
  }
})

for (const options of [{ graphics: false }, { observers: false }]) {
  test(`static fallback preserves sign-in when ${options.graphics === false ? 'canvas' : 'observers'} is unavailable`, () => {
    const page = fixture(options)
    try {
      page.mount()
      page.tick()
      assert.equal(page.root.dataset.motion, 'static')
      assert.equal(page.frames.size, 0)
      assert.equal(
        page.root.querySelector<HTMLElement>('[data-motion-toggle]')?.hidden,
        true
      )
      assert.ok(
        page.view.document.querySelector('header [data-account-action]')
      )
      assert.equal(page.paints.length, options.graphics === false ? 0 : 1)
    } finally {
      page.close()
    }
  })
}

test('only a primary press on the playing tide sends viewport coordinates to the renderer', () => {
  const page = fixture()
  try {
    page.mount()
    page.tick()
    page.press()
    assert.deepEqual(page.plucks, [[157, 251]])
    page.press('[data-pause-label]')
    page.press('[data-tide]', false)
    page.press('[data-tide]', true, 2)
    page.visible(false)
    page.press()
    page.visible(true)
    page.hidden(true)
    page.press()
    page.hidden(false)
    const toggle = page.root.querySelector<HTMLButtonElement>(
      '[data-motion-toggle]'
    )
    assert.ok(toggle)
    toggle.click()
    page.press()
    toggle.click()
    page.reduce(true)
    page.press()
    page.reduce(false)
    page.stop()
    page.press()
    assert.equal(page.plucks.length, 1)
    assert.equal(page.frames.size, 0)
  } finally {
    page.close()
  }
})

test('a lost WebGL context stops drawing and releases the renderer exactly once', () => {
  const page = fixture()
  try {
    page.mount()
    page.tick()
    const canvas = page.view.document.querySelector('canvas[data-tide]')
    assert.ok(canvas)
    canvas.dispatchEvent(new page.view.Event('webglcontextlost'))
    assert.equal(page.root.dataset.motion, 'static')
    assert.equal(page.disposed, 1)
    assert.equal(page.frames.size, 0)
    page.resize(390, 844)
    page.press()
    page.tick()
    assert.equal(page.plucks.length, 0)
    assert.equal(page.paints.length, 1)
    assert.equal(page.frames.size, 0)
    page.stop()
    assert.equal(page.disposed, 1)
  } finally {
    page.close()
  }
})

test('cleanup releases the renderer, observers, frame and preference listener', () => {
  const page = fixture()
  try {
    page.resize(390, 844)
    page.mount()
    page.tick()
    assert.equal(page.disposed, 0)
    page.stop()
    assert.equal(page.frames.size, 0)
    assert.equal(page.disconnected, 2)
    assert.equal(page.preferenceListeners, 0)
    assert.equal(page.root.dataset.motion, undefined)
    assert.equal(page.disposed, 1)
    page.reduce(true)
    page.resize(1440, 900)
    page.hidden(false)
    const button = page.root.querySelector<HTMLButtonElement>(
      '[data-motion-toggle]'
    )
    assert.ok(button)
    button.click()
    page.tick()
    assert.equal(page.frames.size, 0)
  } finally {
    page.close()
  }
})
