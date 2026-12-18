/*
Copyright (C) 2026 LIghtJUNction

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.
*/
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const source = readFileSync(
  new URL('./forge-home.tsx', import.meta.url),
  'utf8'
)
const landingSource = readFileSync(
  new URL('../home/home-landing.tsx', import.meta.url),
  'utf8'
)
const css = readFileSync(
  new URL('../home/homepage-canvas.css', import.meta.url),
  'utf8'
)

test('homepage does not load optional GPU ornament runtimes or announce a rotating hardcoded catalog', () => {
  assert.doesNotMatch(
    source,
    /forge-liquid-accent|forge-metal-window-ornament|metal-fx|liquid-gooey/
  )
  assert.doesNotMatch(source, /HOME_MODEL_NAMES|HOME_MODEL_ROTATION_MS/)
})

test('the homepage mounts only the tide animation and keeps controls outside the canvas', () => {
  assert.match(source, /home-motion|mountHomeMotion|rootRef/)
  assert.match(landingSource, /data-cinema/)
  assert.match(landingSource, /data-tide\b/)
  assert.match(landingSource, /data-motion-toggle/)
  assert.doesNotMatch(landingSource, /data-film|motion-orbit|primaryAction/)
  assert.doesNotMatch(source, /home-directory-gesture|home-directory-link/)
})

test('the active homepage stylesheet disables animation and transitions for reduced motion', () => {
  const reducedMotion = css.match(
    /@media \(prefers-reduced-motion: reduce\) \{([\s\S]*?)\n\}/
  )?.[1]
  assert.ok(reducedMotion)
  assert.match(reducedMotion, /animation: none !important/)
  assert.match(reducedMotion, /transition: none !important/)
})

test('the global homepage omits the retired sections below the tide', () => {
  assert.doesNotMatch(
    landingSource,
    /lmm-(mesh-section|connect|explore|resources|home-footer|core-continue)/
  )
})
