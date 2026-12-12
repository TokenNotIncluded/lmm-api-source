/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { hash, mix as lerp, type Point, type Vec3 } from './sculptures/geometry'
import { signalOrbit } from './sculptures/signal'

type Pointer = {
  x: number
  y: number
  vx: number
  vy: number
  previousX: number
  previousY: number
  active: boolean
}
const pack = (r: number, g: number, b: number) =>
  ((255 << 24) |
    (Math.round(b) << 16) |
    (Math.round(g) << 8) |
    Math.round(r)) >>>
  0
/** Coverage and trails blend with the actual ground, never a black matte. */

export function posterPalette(background: Vec3) {
  const light = background[0] + background[1] + background[2] > 384
  const coverage = (pixel: number, alpha: number) =>
    pack(
      lerp(background[0], pixel & 255, alpha),
      lerp(background[1], (pixel >>> 8) & 255, alpha),
      lerp(background[2], (pixel >>> 16) & 255, alpha)
    )
  return {
    light,
    background: pack(...background),
    coverage,
    ink: (color: Vec3) => {
      // Preserve hue and shading, but give pale materials a printable midtone.
      const luminance =
        color[0] * 0.2126 + color[1] * 0.7152 + color[2] * 0.0722
      const tone = light ? 0.62 : 1
      const rgb = color.map((channel) => {
        const saturated = light
          ? luminance + (channel - luminance) * 1.2
          : channel
        return Math.min(255, Math.max(0, saturated * tone))
      }) as Vec3
      return coverage(pack(...rgb), light ? 1 : 0.96)
    },
  }
}

// A graded ramp softens the light change when a fold turns toward the viewer.
const TONES = 10
type Paint = {
  tones: Uint32Array
  trail: Uint32Array
}
const hexColor = (value: string, fallback: number) => {
  const hex = /^#([a-f\d]{6})$/i.exec(value.trim())
  return hex ? Number.parseInt(hex[1], 16) : fallback
}

export function createHomePoster(
  canvas: HTMLCanvasElement,
  onReady = () => {}
) {
  const context = canvas.getContext('2d', { alpha: false })
  if (!context) return null
  let alive = true,
    ready = false
  let offsets = new Float32Array()
  let scatter = new Float32Array()
  const orbit = signalOrbit()
  // Cache wave phase on the mesh. Only the two shared time factors change per frame.
  const phaseX = new Float32Array(orbit.points.length)
  const phaseY = new Float32Array(orbit.points.length)
  for (const [i, point] of orbit.points.entries()) {
    const phase = 2 * Math.atan2(point.y, point.x) + point.part * 0.045
    phaseX[i] = Math.cos(phase)
    phaseY[i] = Math.sin(phase)
  }
  const [yaw, pitch] = orbit.view ?? [0, 0]
  const cy = Math.cos(yaw),
    sy = Math.sin(yaw),
    cp = Math.cos(pitch),
    sp = Math.sin(pitch)
  // Start in the same pose as the original opening frame. Never reset the orbit.
  let age = 1.15
  // The most recent press owns one short wave. Use the film clock so a
  // suspended tab or paused frame cannot advance the wave independently.
  let pluckedAt = -Infinity,
    originX = 0,
    originY = 0
  const position: Vec3 = [0, 0, 0]
  let bitmap: ImageData | undefined,
    pixels: Uint32Array | undefined,
    depths: Float32Array | undefined
  let width = 0,
    height = 0,
    ratio = 1
  let colors: Paint | undefined
  let palette = posterPalette([23, 23, 23])
  let themeKey: string | undefined
  const refreshTheme = () => {
    const key = document.documentElement.className
    if (key === themeKey) return
    themeKey = key
    const style = getComputedStyle(canvas)
    const color = hexColor(style.getPropertyValue('--poster-ground'), 0x171717)
    palette = posterPalette([
      (color >>> 16) & 255,
      (color >>> 8) & 255,
      color & 255,
    ])
    colors = undefined
  }
  const depthAlpha = (tone: number) =>
    (palette.light ? 0.45 : 0.28) +
    ((palette.light ? 0.55 : 0.72) * tone) / (TONES - 1)
  const paintFor = (points: Point[]) => {
    let paint = colors
    if (!paint) {
      paint = {
        tones: new Uint32Array(points.length * TONES),
        trail: new Uint32Array(points.length),
      }
      for (let i = 0; i < points.length; i++) {
        const pixel = palette.ink(points[i].color)
        for (let tone = 0; tone < TONES - 1; tone++) {
          paint.tones[i * TONES + tone] = palette.coverage(
            pixel,
            depthAlpha(tone)
          )
        }
        // The nearest points catch a little light, like a print highlight.
        const lift = palette.light ? 0 : 0.32
        paint.tones[i * TONES + TONES - 1] = pack(
          lerp(pixel & 255, 246, lift),
          lerp((pixel >>> 8) & 255, 246, lift),
          lerp((pixel >>> 16) & 255, 242, lift)
        )
        paint.trail[i] = palette.coverage(pixel, 0.18)
      }
      colors = paint
    }
    return paint
  }
  return {
    pluck(x: number, y: number) {
      if (!alive || !width || !height) return
      if (x < 0 || x > width || y < 0 || y > height) return
      const scale = Math.min(width * 0.34, height * 0.35)
      originX = (x - width / 2) / scale
      originY = (height / 2 - y) / scale
      pluckedAt = age
    },
    draw(pointer: Pointer, delta: number, still = false) {
      if (!alive) return
      const w = canvas.clientWidth,
        h = canvas.clientHeight
      if (!w || !h) return
      const nextRatio = Math.min(window.devicePixelRatio || 1, 1.5)
      if (width !== w || height !== h || ratio !== nextRatio) {
        ratio = nextRatio
        width = w
        height = h
        canvas.width = Math.round(w * ratio)
        canvas.height = Math.round(h * ratio)
        bitmap = context.createImageData(canvas.width, canvas.height)
        pixels = new Uint32Array(bitmap.data.buffer)
        depths = new Float32Array(canvas.width * canvas.height)
        // A rotation or window resize can cross the sample budget. Reset
        // displacement only when the indices refer to a different set of points.
        const count = Math.min(w < 680 ? 4800 : 12000, orbit.points.length)
        if (offsets.length !== count * 4) {
          offsets = new Float32Array(count * 4)
          scatter = Float32Array.from(
            { length: count * 2 },
            (_, i) => hash(i) - 0.5
          )
        }
      }
      refreshTheme()
      const seconds = still
        ? 0
        : Math.min(0.08, Math.max(0, Number.isFinite(delta) ? delta : 0))
      age += seconds
      const pose = orbit.animate(age)
      const waveX = Math.cos(age * 1.05)
      const waveY = Math.sin(age * 1.05)
      const paint = paintFor(orbit.points)
      const dotSize = Math.max(1, Math.round((w < 640 ? 1.25 : 1.5) * ratio))
      const n = offsets.length / 4
      if (!n || !bitmap || !pixels || !depths) return
      pixels.fill(palette.background)
      depths.fill(-Infinity)
      const scale = Math.min(w * 0.34, h * 0.35),
        centerX = w / 2,
        centerY = h / 2
      const stride = canvas.width,
        rows = canvas.height
      const brushX = pointer.x - pointer.previousX,
        brushY = pointer.y - pointer.previousY
      const segment = brushX * brushX + brushY * brushY
      const speed = Math.min(1600, Math.hypot(pointer.vx, pointer.vy))
      const radius = Math.min(w, h) * (0.22 + speed / 22000)
      const recovery = Math.exp(-20 * seconds)
      const progress = Math.min(1, (age - pluckedAt) / 0.84)
      const front = 2.65 * progress
      const amplitude = Math.min(1, progress * 10) * (1 - progress ** 2) ** 2
      for (let i = 0; i < n; i++) {
        const sample = Math.floor((i / n) * orbit.points.length)
        const point = orbit.points[sample]
        position[0] = point.x
        position[1] = point.y
        position[2] = point.z
        pose(point, position)
        let x = position[0] * cy + position[2] * sy
        const rz = position[2] * cy - position[0] * sy
        let y = position[1] * cp + rz * sp
        let z = rz * cp - position[1] * sp
        // Flex the fold outward and lift the crest into the light. A compact
        // profile with flat edges rejoins the moving surface without a seam.
        let crest = 0
        if (amplitude > 0) {
          const rx = x - originX
          const ry = y - originY
          const distance = Math.sqrt(rx * rx + ry * ry + 0.12 * z * z)
          const band = (distance - front) / 0.36
          if (Math.abs(band) < 1) {
            crest = amplitude * (1 - band * band) ** 2
            const push = (0.105 * crest) / Math.max(0.28, distance)
            x += push * rx
            y += push * ry
            z += 0.22 * crest
          }
        }
        // Upper-left light grazes the front folds as the orbit rotates.
        const wave = phaseX[sample] * waveX + phaseY[sample] * waveY
        const highlight = Math.max(0, (wave - 0.76) / 0.24)
        const light =
          0.59 +
          z * 0.56 +
          (y - x) * 0.115 +
          highlight * highlight * 0.35 +
          crest * 0.24
        const size = dotSize === 1 && light > 0.91 ? 2 : dotSize
        const depth = Math.min(
          TONES - 1,
          Math.max(0, Math.round(light * (TONES - 1)))
        )
        const pixel = paint.tones[sample * TONES + depth]
        const perspective = 3.9 / (3.9 - z * 0.42)
        const px = centerX + x * scale * perspective
        const py = centerY - y * scale * perspective
        const index = i * 4
        let fx = 0,
          fy = 0
        if (pointer.active && !still) {
          const along = segment
            ? Math.max(
                0,
                Math.min(
                  1,
                  ((px - pointer.previousX) * brushX +
                    (py - pointer.previousY) * brushY) /
                    segment
                )
              )
            : 1
          const dx = px - (pointer.previousX + brushX * along),
            dy = py - (pointer.previousY + brushY * along)
          const distanceSquared = dx * dx + dy * dy
          if (distanceSquared < radius * radius) {
            const force = (1 - Math.sqrt(distanceSquared) / radius) ** 2
            fx =
              force *
              (pointer.vx * 0.16 +
                dx * 0.25 +
                scatter[i * 2] * (35 + speed * 0.06))
            fy =
              force *
              (pointer.vy * 0.07 +
                dy * 0.35 +
                scatter[i * 2 + 1] * (30 + speed * 0.09))
          }
        }
        // Closed-form critical damping: return time does not depend on fps.
        const gapX = offsets[index] - fx,
          gapY = offsets[index + 1] - fy
        const springX = offsets[index + 2] + 20 * gapX,
          springY = offsets[index + 3] + 20 * gapY
        offsets[index] = fx + (gapX + springX * seconds) * recovery
        offsets[index + 1] = fy + (gapY + springY * seconds) * recovery
        offsets[index + 2] =
          (offsets[index + 2] - 20 * springX * seconds) * recovery
        offsets[index + 3] =
          (offsets[index + 3] - 20 * springY * seconds) * recovery
        const ox = offsets[index],
          oy = offsets[index + 1]
        const dx = Math.round((px + ox) * ratio),
          dy = Math.round((py + oy) * ratio)
        for (
          let row = Math.max(0, dy);
          row < Math.min(rows, dy + size);
          row++
        ) {
          for (
            let col = Math.max(0, dx);
            col < Math.min(stride, dx + size);
            col++
          ) {
            const slot = row * stride + col
            if (z < depths[slot]) continue
            depths[slot] = z
            pixels[slot] = pixel
          }
        }
        // Trace the actual displacement back toward rest, including
        // vertical and leftward gestures. Trails never cover solid dots.
        const span = Math.max(Math.abs(ox), Math.abs(oy))
        if (span > 2) {
          const length = Math.min(span * 0.36, 55) * ratio
          const stepX = ox / span
          const stepY = oy / span
          for (let step = 1; step <= length; step++) {
            const col = Math.round(dx - stepX * step)
            const row = Math.round(dy - stepY * step)
            if (row < 0 || row >= rows || col < 0 || col >= stride) continue
            const slot = row * stride + col
            if (depths[slot] === -Infinity) pixels[slot] = paint.trail[sample]
          }
        }
      }
      context.putImageData(bitmap, 0, 0)
      // Notify only after a real frame. A microtask avoids re-entering the owner.
      if (!ready) {
        ready = true
        canvas.dataset.sculpture = 'signalOrbit'
        canvas.dataset.ready = 'true'
        queueMicrotask(() => {
          if (alive) onReady()
        })
      }
    },
    dispose() {
      alive = false
      delete canvas.dataset.ready
      delete canvas.dataset.sculpture
      canvas.width = 0
      canvas.height = 0
      bitmap = undefined
      pixels = undefined
      depths = undefined
      colors = undefined
    },
  }
}
