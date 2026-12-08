/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { TAU, type Point, type Sculpture, type Vec3 } from './geometry'

const ROWS = 48
const COLUMNS = 96

/** Shared sample identity makes the orbit, sphere and planes morph continuously. */
function field(sample: (u: number, v: number, row: number) => Vec3): Sculpture {
  const points: Point[] = []
  for (let row = 0; row < ROWS; row++) {
    for (let column = 0; column < COLUMNS; column++) {
      const u = ((column + row * 0.47) % COLUMNS) / COLUMNS
      const v = (row + 0.5) / ROWS
      const [x, y, z] = sample(u, v, row)
      points.push({
        x,
        y,
        z,
        part: row,
        color:
          (row * COLUMNS + column) % 79 === 0
            ? [145, 169, 201]
            : [232, 234, 230],
      })
    }
  }
  return {
    points,
    view: [0.32, -0.4],
    animate(seconds) {
      const yaw = seconds * 0.055
      const c = Math.cos(yaw),
        s = Math.sin(yaw)
      const pitch = Math.sin(seconds * 0.16) * 0.055
      const cp = Math.cos(pitch),
        sp = Math.sin(pitch)
      return (_point, position) => {
        const x = position[0] * c + position[2] * s
        const z = position[2] * c - position[0] * s
        const y = position[1]
        position[0] = x
        position[1] = y * cp - z * sp
        position[2] = y * sp + z * cp
      }
    },
  }
}

export function signalOrbit() {
  return field((u, v) => {
    const a = u * TAU,
      b = v * TAU
    const radius = 0.77 + 0.25 * Math.cos(b)
    return [radius * Math.cos(a), radius * Math.sin(a), 0.25 * Math.sin(b)]
  })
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
    return [(u - 0.5) * 1.75, (y - 0.5) * 1.3, (layer - 1) * 0.42]
  })
}
