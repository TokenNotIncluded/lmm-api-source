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

// Depth tones: far points recede into the ground, near points stay solid.
const TONES = 6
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
  // Sparse, stable samples retain the silhouette without a dense moving texture.
  const count = canvas.clientWidth < 680 ? 4800 : 12000
  const offsets = new Float32Array(count * 4)
  const scatter = Float32Array.from(
    { length: count * 2 },
    (_, i) => hash(i) - 0.5
  )
  const orbit = signalOrbit()
  const [yaw, pitch] = orbit.view ?? [0, 0]
  const cy = Math.cos(yaw),
    sy = Math.sin(yaw),
    cp = Math.cos(pitch),
    sp = Math.sin(pitch)
  // Start in the same pose as the original opening frame. Never reset the orbit.
  let age = 1.15
  const position: Vec3 = [0, 0, 0]
  let bitmap: ImageData | undefined,
    pixels: Uint32Array | undefined,
    depths: Float32Array | undefined,
    ground: Uint32Array | undefined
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
    paintGround()
  }
  /** Geometry carries the depth; the stage stays flat and neutral. */
  const paintGround = () => {
    ground?.fill(palette.background)
  }
  const depthAlpha = (tone: number) =>
    (palette.light ? 0.45 : 0.2) +
    ((palette.light ? 0.55 : 0.8) * tone) / (TONES - 1)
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
        const lift = palette.light ? 0 : 0.08
        paint.tones[i * TONES + TONES - 1] = pack(
          lerp(pixel & 255, 246, lift),
          lerp((pixel >>> 8) & 255, 246, lift),
          lerp((pixel >>> 16) & 255, 242, lift)
        )
        paint.trail[i] = palette.coverage(pixel, 0.14)
      }
      colors = paint
    }
    return paint
  }
  return {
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
        ground = new Uint32Array(canvas.width * canvas.height)
        themeKey = undefined
      }
      refreshTheme()
      const seconds = still
        ? 0
        : Math.min(0.08, Math.max(0, Number.isFinite(delta) ? delta : 0))
      age += seconds
      const pose = orbit.animate(age)
      const paint = paintFor(orbit.points)
      // Free-floating stipple: no lattice, so no brick rows or moiré bands.
      const size = Math.max(1, Math.round((w < 480 ? 1.25 : 1.5) * ratio)),
        round = size >= 3,
        trailStart = size + 1
      const n = Math.min(count, orbit.points.length)
      if (!n || !bitmap || !pixels || !depths || !ground) return
      pixels.set(ground)
      depths.fill(-Infinity)
      const scale = Math.min(w * 0.34, h * 0.35),
        centerX = w / 2,
        centerY = h * 0.48
      const stride = canvas.width,
        rows = canvas.height
      const brushX = pointer.x - pointer.previousX,
        brushY = pointer.y - pointer.previousY
      const segment = brushX * brushX + brushY * brushY
      const speed = Math.min(1600, Math.hypot(pointer.vx, pointer.vy))
      const radius = Math.min(w, h) * (0.22 + speed / 22000)
      const recovery = Math.exp(-20 * seconds)
      for (let i = 0; i < n; i++) {
        const sample = Math.floor((i / n) * orbit.points.length)
        const point = orbit.points[sample]
        position[0] = point.x
        position[1] = point.y
        position[2] = point.z
        pose(point, position)
        const x = position[0] * cy + position[2] * sy
        const rz = position[2] * cy - position[0] * sy
        const y = position[1] * cp + rz * sp
        const z = rz * cp - position[1] * sp
        const depth = Math.min(
          TONES - 1,
          Math.max(0, Math.round((z + 0.9) * 0.55 * (TONES - 1)))
        )
        const pixel = paint.tones[sample * TONES + depth]
        const trail = paint.trail[sample]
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
          const distance = Math.hypot(dx, dy)
          if (distance < radius) {
            const force = Math.pow(1 - distance / radius, 2)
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
          const edgeRow = row === dy || row === dy + size - 1
          for (
            let col = Math.max(0, dx);
            col < Math.min(stride, dx + size);
            col++
          ) {
            // Rounded dots: drop the four corners of larger brushes.
            if (round && edgeRow && (col === dx || col === dx + size - 1)) {
              continue
            }
            const slot = row * stride + col
            if (z < depths[slot]) continue
            depths[slot] = z
            pixels[slot] = pixel
          }
        }
        if (Math.abs(ox) > 2) {
          const ty = Math.round((py + oy * 0.75) * ratio),
            tx = Math.round((px + ox * 0.62) * ratio)
          const length = Math.round(
            Math.min(55, Math.abs(ox) * 0.36) * ratio + trailStart
          )
          if (ty >= 0 && ty < rows) {
            for (
              let col = Math.max(0, tx);
              col < Math.min(stride, tx + length);
              col++
            ) {
              const slot = ty * stride + col
              if (depths[slot] === -Infinity) pixels[slot] = trail
            }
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
      ground = undefined
      colors = undefined
    },
  }
}
