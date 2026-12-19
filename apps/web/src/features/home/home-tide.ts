/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { animateCoast, paintCoast } from './coast'

const preferenceKey = 'lmm:coast:v1'
function preferred() {
  try {
    return localStorage.getItem(preferenceKey)
  } catch {
    return null
  }
}

// A ragged, closed brush front. Reversing the stroke reuses the same mask
// and exact same animation time, even when interrupted halfway through.
function reveal(p: CanvasRenderingContext2D, x: number, y: number, r: number) {
  p.beginPath()
  for (let i = 0; i < 288; i++) {
    const a = (Math.PI * i) / 144
    const k =
      r *
      (1 +
        0.042 * Math.sin(5 * a) +
        0.013 * Math.cos(13 * a) +
        0.009 * Math.sin(47 * a) +
        0.003 * Math.cos(95 * a))
    p.lineTo(x + k * Math.cos(a), y + k * Math.sin(a))
  }
  p.closePath()
  p.clip()
}

export function createTide(
  canvas: HTMLCanvasElement,
  _name: string,
  refresh: () => void
) {
  const surface = canvas.getContext('2d', { alpha: false })
  if (!surface || typeof Path2D === 'undefined') return null
  const ctx = surface
  const button = canvas.parentElement?.querySelector<HTMLButtonElement>(
    '[data-illustration-toggle]'
  )
  const inkLayer = document.createElement('canvas')
  const colorLayer = document.createElement('canvas')
  const pen = inkLayer.getContext('2d', { alpha: false })
  const pigment = colorLayer.getContext('2d', { alpha: false })
  if (!pen || !pigment) return null
  const saved = preferred()
  let target = saved === 'ink' ? 0 : 1
  // The first frame is already the selected artwork; only a gesture reveals the other plate.
  let amount = target
  let night = false,
    ready = false,
    clock = 0,
    w = 0,
    height = 0
  let centerX = 0.78,
    centerY = 0.4
  let previous: HTMLCanvasElement | null = null
  let fade = 0
  let jump = false
  let erasing = false
  let lastState = ''
  function labels() {
    if (!button) return
    button.hidden = false
    button.querySelector('[data-ink]')?.toggleAttribute('hidden', !target)
    button.querySelector('[data-color]')?.toggleAttribute('hidden', !!target)
  }
  function switchArt(x = 0.5, y = 0.56) {
    if (amount === 0 || amount === 1) {
      // Expand the destination from the tap, even when erasing pigment.
      erasing = amount === 1
      centerX = x
      centerY = y
    }
    target = 1 - target
    jump = true
    labels()
    try {
      localStorage.setItem(preferenceKey, target ? 'color' : 'ink')
    } catch {
      /* Private browsing can disable storage. */
    }
    refresh()
  }
  const press = () => switchArt(0.08, 0.94)
  function clearFade() {
    if (previous) previous.width = previous.height = 0
    previous = null
    fade = 0
  }
  function prepare(still: boolean) {
    const rect = canvas.getBoundingClientRect()
    if (!rect.width || !rect.height) return false
    const scale = Math.min(
      window.devicePixelRatio || 1,
      2,
      Math.sqrt(1_550_000 / (rect.width * rect.height))
    )
    const width = Math.round(rect.width * scale)
    const h = Math.round(rect.height * scale)
    const dark = document.documentElement.classList.contains('dark')
    const resized = !ready || width !== canvas.width || h !== canvas.height
    if (!resized && dark === night) return true
    clearFade()
    if (!resized && !still) {
      previous = document.createElement('canvas')
      previous.width = width
      previous.height = h
      const copy = previous.getContext('2d')
      if (copy) {
        copy.drawImage(canvas, 0, 0)
        fade = 1
      }
    }
    night = dark
    height = h
    w = (width * 1000) / h
    for (const layer of [canvas, inkLayer, colorLayer]) {
      layer.width = width
      layer.height = h
    }
    for (const layer of [pen, pigment]) {
      layer?.setTransform(h / 1000, 0, 0, h / 1000, 0, 0)
      if (layer) paintCoast(layer, w, night, layer === pen)
    }
    ready = true
    return true
  }
  function draw(elapsed: number, still: boolean, dirty: boolean) {
    if ((dirty || !ready) && !prepare(still)) return
    if (!still) {
      clock += elapsed
      amount = Math.max(
        0,
        Math.min(1, amount + ((target ? 1 : -1) * elapsed) / 0.98)
      )
    } else if (
      jump ||
      !canvas.hasAttribute('data-ready') ||
      window.matchMedia('(prefers-reduced-motion: reduce)').matches
    ) {
      amount = target
    }
    jump = false
    const x = centerX * w,
      y = centerY * 1000
    const progress = erasing ? 1 - amount : amount
    const radius =
      1.09 *
      Math.hypot(Math.max(x, w - x), Math.max(y, 1000 - y)) *
      progress *
      progress *
      (3 - 2 * progress)
    ctx.save()
    ctx.scale(height / 1000, height / 1000)
    if (progress < 1) {
      ctx.drawImage(erasing ? colorLayer : inkLayer, 0, 0, w, 1000)
      animateCoast(ctx, w, night, !erasing, clock)
    }
    if (progress > 0) {
      if (progress < 1) reveal(ctx, x, y, radius)
      ctx.drawImage(erasing ? inkLayer : colorLayer, 0, 0, w, 1000)
      animateCoast(ctx, w, night, erasing, clock)
    }
    ctx.restore()
    if (previous) {
      fade = still ? 0 : Math.max(0, fade - elapsed / 0.42)
      if (fade) {
        ctx.globalAlpha = fade * fade * (3 - 2 * fade)
        ctx.drawImage(previous, 0, 0)
        ctx.globalAlpha = 1
      } else clearFade()
    }
    const state = amount === 0 ? 'ink' : amount === 1 ? 'color' : 'painting'
    const changed = state !== lastState
    if (changed) {
      lastState = state
      canvas.dataset.illustration = state
      canvas.dataset.ready = 'true'
    }
    if (changed || state === 'painting' || dirty) {
      canvas.toggleAttribute(
        'data-painted-left',
        Math.hypot(x - 0.09 * w, y - 948) < radius !== erasing
      )
      canvas.toggleAttribute(
        'data-painted-right',
        Math.hypot(x - 0.94 * w, y - 948) < radius !== erasing
      )
    }
  }
  // Forge mounts in a layout effect, so paint the real scene before its first visible frame.
  if (!document.hidden) draw(0, true, true)
  button?.addEventListener('click', press)
  labels()
  refresh()
  return {
    draw,
    pluck(clientX: number, clientY: number) {
      const rect = canvas.getBoundingClientRect()
      if (rect.width && rect.height) {
        switchArt(
          (clientX - rect.left) / rect.width,
          (clientY - rect.top) / rect.height
        )
      }
    },
    dispose() {
      clearFade()
      inkLayer.width =
        inkLayer.height =
        colorLayer.width =
        colorLayer.height =
          0
      button?.removeEventListener('click', press)
      if (button) button.hidden = true
      delete canvas.dataset.ready
      delete canvas.dataset.illustration
      canvas.removeAttribute('data-painted-left')
      canvas.removeAttribute('data-painted-right')
    },
  }
}
