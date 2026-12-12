/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { createHomePoster } from './home-poster'

const pointer = {
  x: 32,
  y: 32,
  vx: 0,
  vy: 0,
  previousX: 32,
  previousY: 32,
  active: false,
}

function fixture() {
  const root = { className: 'dark' }
  let ground = '#070707'
  const previous = new Map<string, PropertyDescriptor | undefined>()
  const globals = {
    window: { devicePixelRatio: 1 },
    document: {
      documentElement: root,
      createElement() {
        throw new Error('The sculpture must not depend on image decoding')
      },
    },
    getComputedStyle: () => ({ getPropertyValue: () => ground }),
  }
  for (const [key, value] of Object.entries(globals)) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key))
    Object.defineProperty(globalThis, key, { configurable: true, value })
  }
  const posters: NonNullable<ReturnType<typeof createHomePoster>>[] = []
  return {
    canvas(onReady = () => {}, initialWidth = 64) {
      let pixels = new Uint8ClampedArray()
      const element = {
        clientWidth: initialWidth,
        clientHeight: initialWidth,
        width: 0,
        height: 0,
        dataset: {} as Record<string, string>,
        getContext: () => ({
          createImageData: (width: number, height: number) => ({
            width,
            height,
            data: new Uint8ClampedArray(width * height * 4),
          }),
          putImageData: (image: ImageData) => {
            pixels = new Uint8ClampedArray(image.data)
          },
        }),
      }
      const poster = createHomePoster(
        element as unknown as HTMLCanvasElement,
        onReady
      )
      assert.ok(poster)
      posters.push(poster)
      return { element, poster, pixels: () => pixels }
    },
    light() {
      root.className = 'light'
      ground = '#f6f4f0'
    },
    close() {
      for (const poster of posters) poster.dispose()
      for (const [key, descriptor] of previous) {
        if (descriptor) Object.defineProperty(globalThis, key, descriptor)
        else Reflect.deleteProperty(globalThis, key)
      }
    },
  }
}

test('the interactive orbit keeps moving without cycling through provider marks', () => {
  const view = fixture()
  try {
    const { element, poster, pixels } = view.canvas()
    poster.draw(pointer, 0, true)
    assert.equal(element.dataset.ready, 'true')
    const first = pixels()
    assert.ok(first.some((n, i) => i % 4 !== 3 && n !== 7))
    // Cross the former automatic provider rotation, even with stale picker state.
    element.dataset.protocol = 'chat'
    for (let i = 0; i < 345; i++) {
      poster.draw(pointer, 0.08)
      assert.equal(element.dataset.sculpture, 'signalOrbit')
    }
    assert.notDeepEqual(pixels(), first)
    const paused = pixels()
    poster.draw(pointer, 1, true)
    assert.deepEqual(pixels(), paused)
  } finally {
    view.close()
  }
})

test('pause freezes brush offsets, theme redraws use light pixels, disposal is final', () => {
  const view = fixture()
  try {
    const { element, poster, pixels } = view.canvas()
    const brush = { ...pointer, active: true, vx: 500 }
    for (let i = 0; i < 5; i++) poster.draw(brush, 1 / 30)
    poster.draw(brush, 0, true)
    const frozen = pixels()
    poster.draw(pointer, 0.06, true)
    assert.deepEqual(pixels(), frozen)
    view.light()
    poster.draw(pointer, 0, true)
    assert.deepEqual(Array.from(pixels().slice(0, 4)), [246, 244, 240, 255])
    poster.dispose()
    assert.equal(element.width, 0)
    assert.equal(element.height, 0)
    assert.equal(element.dataset.ready, undefined)
    const disposed = pixels()
    poster.draw(brush, 0.08)
    assert.deepEqual(pixels(), disposed)
  } finally {
    view.close()
  }
})

test('ready fires once after the first real frame, not at construction or after disposal', async () => {
  const view = fixture()
  try {
    let calls = 0
    const first = view.canvas(() => calls++)
    await Promise.resolve()
    assert.equal(calls, 0)
    first.poster.draw(pointer, 0, true)
    first.poster.draw(pointer, 0, true)
    await Promise.resolve()
    assert.equal(calls, 1)
    const second = view.canvas(() => calls++)
    second.poster.draw(pointer, 0, true)
    second.poster.dispose()
    await Promise.resolve()
    assert.equal(calls, 1)
  } finally {
    view.close()
  }
})

test('rotating across the point budget matches a fresh drawing at either width', () => {
  const view = fixture()
  try {
    const resized = view.canvas(undefined, 390)
    for (const width of [390, 720, 390]) {
      const fresh = view.canvas(undefined, width)
      resized.element.clientWidth = width
      resized.element.clientHeight = width
      fresh.poster.draw(pointer, 0, true)
      resized.poster.draw(pointer, 0, true)
      assert.deepEqual(resized.pixels(), fresh.pixels())
    }
  } finally {
    view.close()
  }
})

test('a tap lifts nearby strands first, crosses the orbit and settles without drift', () => {
  const view = fixture()
  try {
    for (const width of [390, 720]) {
      const idle = view.canvas(undefined, width)
      const tapped = view.canvas(undefined, width)
      const advance = () => {
        idle.poster.draw(pointer, 0.08)
        tapped.poster.draw(pointer, 0.08)
      }
      const changed = (left: boolean) => {
        const before = idle.pixels()
        const after = tapped.pixels()
        return after.some(
          (value, i) =>
            value !== before[i] && (i >> 2) % width < width / 2 === left
        )
      }
      advance()
      tapped.poster.pluck(width * 0.76, width / 2)
      advance()
      assert.ok(changed(false))
      assert.ok(!changed(true))
      const frozen = tapped.pixels()
      tapped.poster.draw(pointer, 1, true)
      assert.deepEqual(tapped.pixels(), frozen)
      for (let i = 0; i < 5; i++) advance()
      assert.ok(changed(true))
      for (let i = 0; i < 5; i++) advance()
      assert.deepEqual(tapped.pixels(), idle.pixels())
    }
  } finally {
    view.close()
  }
})
