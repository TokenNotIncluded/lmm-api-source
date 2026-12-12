/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { TAU, type Point, type Sculpture, type Vec3 } from './geometry'

const ROWS = 48
// Both 4,800 and 12,000 samples cover every strand, including on phones.
const COLUMNS = 250

/** Shared sample identity makes the orbit, sphere and planes morph continuously. */
function field(
  sample: (u: number, v: number, row: number) => Vec3,
  rollRate = 0
): Sculpture {
  const points: Point[] = []
  for (let row = 0; row < ROWS; row++) {
    for (let column = 0; column < COLUMNS; column++) {
      const u = ((column + row * 0.35) % COLUMNS) / COLUMNS
      const v = (row + 0.5) / ROWS
      const [x, y, z] = sample(u, v, row)
      // A cool filament follows each fold. Colour stays attached to its sample.
      const edge = Math.pow(Math.abs(2 * v - 1), 4)
      const glint = (1 + Math.cos(TAU * (u * 2 + v * 0.48 - 0.3))) / 2
      const light = 0.38 * edge + 0.62 * glint
      points.push({
        x,
        y,
        z,
        part: row,
        color: [65 + 105 * v + 85 * light, 185 - 75 * v + 70 * light, 255],
      })
    }
  }
  return {
    points,
    view: [0.08, -0.14],
    animate(seconds) {
      const yaw = Math.sin(seconds * 0.42) * 0.32
      const c = Math.cos(yaw),
        s = Math.sin(yaw)
      const roll = seconds * rollRate
      const cr = Math.cos(roll),
        sr = Math.sin(roll)
      const pitch = Math.sin(seconds * 0.38) * 0.12
      const cp = Math.cos(pitch),
        sp = Math.sin(pitch)
      return (_point, position) => {
        const dx = position[0] * cr - position[1] * sr
        const y = position[0] * sr + position[1] * cr
        const x = dx * c + position[2] * s
        const z = position[2] * c - dx * s
        position[0] = x
        position[1] = y * cp - z * sp
        position[2] = y * sp + z * cp
      }
    },
  }
}

export function signalOrbit() {
  return field((u, v) => {
    // The same band fans into separate paths and then folds back together.
    const a = u * TAU
    const offset = (v - 0.5) * 4.7
    const fold = 3 * a + offset
    // A shallow second harmonic breaks the symmetry of the three folds.
    const radius =
      0.89 + 0.265 * Math.cos(fold) + 0.095 * Math.sin(2 * a - offset * 0.55)
    return [
      radius * Math.cos(a),
      radius * Math.sin(a),
      0.48 * Math.sin(fold) + 0.105 * Math.cos(2 * a),
    ]
  }, 0.12)
}

export function signalSphere() {
  return field((u, v) => {
    const y = 1 - 2 * v
    const radius = Math.sqrt(1 - y * y)
    return [radius * Math.cos(u * TAU), y, radius * Math.sin(u * TAU)]
  })
}

export function signalPanels() {
  return field((u, _v, row) => {
    const layer = Math.floor(row / 16)
    const y = ((row % 16) + 0.5) / 16
    const wave = Math.sin(TAU * (u - layer * 0.14) + y * 1.2)
    return [
      (u - 0.5) * 1.96,
      (y - 0.5) * 1.18 + 0.23 * wave,
      (layer - 1) * 0.48,
    ]
  })
}
