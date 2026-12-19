/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { animateCoast } from './coast'
import { createTide } from './home-tide'

function withBrowser<T>(values: Record<string, unknown>, action: () => T): T {
  const definitions = Object.entries({
    Path2D: class {
      rect() {}
      arc() {}
      moveTo() {}
      closePath() {}
      ellipse() {}
    },
    ...values,
  })
  const previous = definitions.map(([key]) =>
    Object.getOwnPropertyDescriptor(globalThis, key)
  )
  try {
    for (const [key, value] of definitions)
      Object.defineProperty(globalThis, key, { configurable: true, value })
    return action()
  } finally {
    definitions.forEach(([key], index) => {
      const saved = previous[index]
      if (saved) Object.defineProperty(globalThis, key, saved)
      else Reflect.deleteProperty(globalThis, key)
    })
  }
}

function pen(methods: Record<string, unknown> = {}) {
  return new Proxy(
    { ...methods },
    {
      get(target, key) {
        return (
          target[key as string] ??
          (String(key).endsWith('Gradient')
            ? () => ({ addColorStop() {} })
            : () => undefined)
        )
      },
    }
  ) as unknown as CanvasRenderingContext2D
}

function grassFrame(width: number, time: number) {
  const blades: { root: [number, number]; tip: [number, number] }[] = []
  let root: [number, number] | undefined
  let tip: [number, number] | undefined
  const surface = pen({
    beginPath() {
      tip = undefined
    },
    moveTo(x: number, y: number) {
      root = [x, y]
    },
    quadraticCurveTo(_x: number, _y: number, x: number, y: number) {
      tip = [x, y]
    },
    stroke() {
      if (surface.lineWidth === 1.4 && root && tip) blades.push({ root, tip })
    },
  })
  animateCoast(surface, width, true, false, time)
  return blades
}

test('the 52 grass blades sway without changing root or length between frames', () =>
  withBrowser({}, () => {
    for (const width of [410, 1520]) {
      const first = grassFrame(width, 0)
      assert.equal(first.length, 52)
      for (const time of [0.05, 0.18, 0.9, 9]) {
        const next = grassFrame(width, time)
        assert.deepEqual(
          next.map(({ root, tip }) => [root, tip[1]]),
          first.map(({ root, tip }) => [root, tip[1]])
        )
        assert.ok(next.some(({ tip }, i) => tip[0] !== first[i]?.tip[0]))
      }
    }
  }))

for (const [preference, mode] of [
  [null, 'color'],
  ['ink', 'ink'],
  ['color', 'color'],
]) {
  test(`the first rendered coast already shows ${mode} with preference ${preference}`, () => {
    const canvas = {
      width: 300,
      height: 150,
      dataset: {} as Record<string, string>,
      getBoundingClientRect: () => ({ width: 840, height: 600 }),
      getContext: () => pen(),
      hasAttribute: () => Boolean(canvas.dataset.ready),
      toggleAttribute() {},
      removeAttribute() {},
    }
    withBrowser(
      {
        document: {
          hidden: false,
          documentElement: { classList: { contains: () => true } },
          createElement: () => ({
            width: 0,
            height: 0,
            getContext: () => pen(),
          }),
        },
        window: { devicePixelRatio: 1, matchMedia: () => ({ matches: false }) },
        localStorage: { getItem: () => preference },
      },
      () => {
        const tide = createTide(
          canvas as unknown as HTMLCanvasElement,
          'LMM API',
          () => {}
        )
        assert.ok(tide)
        try {
          const readyBeforeAnimation = canvas.dataset.ready
          tide.draw(1 / 60, false, true)
          assert.deepEqual(
            { readyBeforeAnimation, illustration: canvas.dataset.illustration },
            { readyBeforeAnimation: 'true', illustration: mode }
          )
        } finally {
          tide.dispose()
        }
      }
    )
  })
}
