/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { createHomePoster } from './home-poster'
import { createTide } from './home-tide'

/** One canvas, one frame loop. A hidden or off-screen page schedules no work. */
export function mountHomeMotion(root: HTMLElement) {
  const cinema = root.querySelector<HTMLElement>('[data-cinema]')
  const canvas = root.querySelector<HTMLCanvasElement>('[data-film]')
  if (!cinema || !canvas) return () => {}
  const film = createHomePoster(canvas, () => refresh())
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)')
  const fine = window.matchMedia('(hover: hover) and (pointer: fine)')
  const connection = (
    navigator as Navigator & { connection?: { saveData?: boolean } }
  ).connection
  const toggle = root.querySelector<HTMLButtonElement>('[data-motion-toggle]')
  let frame: number | null = null,
    disposed = false,
    visible = true,
    paused = connection?.saveData === true
  let dirty = true,
    last = 0
  const pointer = {
    x: 0,
    y: 0,
    vx: 0,
    vy: 0,
    previousX: 0,
    previousY: 0,
    active: false,
  }
  let pointerTarget = { x: 0, y: 0, active: false }
  const supported =
    typeof window.IntersectionObserver === 'function' &&
    typeof window.ResizeObserver === 'function'
  const sea =
    root.parentElement?.querySelector<HTMLCanvasElement>('[data-tide]') ?? null
  const label = root.querySelector('h1')?.textContent ?? 'LMM API'
  let tide: ReturnType<typeof createTide> = null
  const controls = () => {
    root.dataset.motion =
      !film || !supported
        ? 'static'
        : reduced.matches
          ? 'reduced'
          : paused
            ? 'paused'
            : 'playing'
    if (!toggle) return
    toggle.hidden = !film || !supported || reduced.matches
    toggle.setAttribute('aria-pressed', String(paused))
    for (const [selector, hidden] of [
      ['[data-play-label]', !paused],
      ['[data-play-icon]', !paused],
      ['[data-pause-label]', paused],
      ['[data-pause-icon]', paused],
    ] as const) {
      toggle
        .querySelector<HTMLElement>(selector)
        ?.toggleAttribute('hidden', hidden)
    }
    toggle.setAttribute(
      'aria-label',
      toggle.querySelector<HTMLElement>(
        paused ? '[data-play-label]' : '[data-pause-label]'
      )?.textContent ?? ''
    )
  }
  const schedule = () => {
    if (frame === null && film && !disposed && !document.hidden && visible) {
      frame = requestAnimationFrame(render)
    }
  }
  const refresh = () => {
    dirty = true
    schedule()
  }
  function render(now: number) {
    frame = null
    if (disposed || document.hidden || !visible) return
    const budget =
      window.innerWidth > 900 && fine.matches ? 1000 / 60 : 1000 / 30
    const elapsed = last ? Math.min(80, now - last) : budget
    // Allow for whole-millisecond frame timestamps (16 / 32 ms).
    if (!dirty && elapsed + 1.5 < budget) {
      schedule()
      return
    }
    last = now
    const animate = !reduced.matches && !paused && supported
    pointer.previousX = pointer.x
    pointer.previousY = pointer.y
    pointer.x += (pointerTarget.x - pointer.x) * (1 - Math.exp(-elapsed / 75))
    pointer.y += (pointerTarget.y - pointer.y) * (1 - Math.exp(-elapsed / 75))
    const seconds = Math.max(elapsed / 1000, 0.001)
    const vx = Math.max(
      -1600,
      Math.min(1600, (pointer.x - pointer.previousX) / seconds)
    )
    const vy = Math.max(
      -1600,
      Math.min(1600, (pointer.y - pointer.previousY) / seconds)
    )
    pointer.vx += (vx - pointer.vx) * (1 - Math.exp(-elapsed / 110))
    pointer.vy += (vy - pointer.vy) * (1 - Math.exp(-elapsed / 110))
    pointer.active = pointerTarget.active && animate
    film?.draw(pointer, elapsed / 1000, !animate)
    tide?.draw(elapsed / 1000, !animate, dirty)
    dirty = false
    if (animate) schedule()
  }
  const brush = (
    clientX: number,
    clientY: number,
    source: EventTarget | null,
    press = false
  ) => {
    if (!film || !supported || paused || reduced.matches) return
    const eventTarget = source as Element | null
    if (typeof eventTarget?.closest !== 'function') return
    if (
      eventTarget?.closest(
        'a, button, input, textarea, select, summary, [contenteditable]'
      )
    ) {
      return
    }
    const rect = canvas.getBoundingClientRect()
    if (press && visible && !document.hidden) {
      tide?.pluck(clientX, clientY)
      film.pluck(clientX - rect.left, clientY - rect.top)
    }
    if (!pointerTarget.active) {
      pointer.x = pointer.previousX = clientX - rect.left
      pointer.y = pointer.previousY = clientY - rect.top
      pointer.vx = pointer.vy = 0
    }
    pointerTarget = {
      x: clientX - rect.left,
      y: clientY - rect.top,
      active: true,
    }
    schedule()
  }
  const move = (event: PointerEvent) => {
    if (
      fine.matches ||
      event.pointerType === 'touch' ||
      event.pointerType === 'pen'
    ) {
      brush(
        event.clientX,
        event.clientY,
        event.target,
        event.type === 'pointerdown' && event.isPrimary && event.button === 0
      )
    }
  }
  // Native scrolling cancels pointer events. Passive touch events keep the
  // same brush alive without blocking scrolling, zooming or browser gestures.
  const touch = (event: TouchEvent) => {
    if (event.touches.length !== 1) {
      leave()
      return
    }
    brush(event.touches[0].clientX, event.touches[0].clientY, event.target)
  }
  const leave = () => {
    if (!pointerTarget.active) return
    pointerTarget.active = false
    schedule()
  }
  const preference = () => {
    pointerTarget.active = false
    last = 0
    controls()
    refresh()
  }
  const pause = () => {
    paused = !paused
    preference()
  }
  const visibility = () => {
    if (frame !== null) cancelAnimationFrame(frame)
    frame = null
    last = 0
    if (!document.hidden) refresh()
  }
  const observer = supported
    ? new window.IntersectionObserver(([entry]) => {
        visible = entry.isIntersecting
        last = 0
        if (!visible && frame !== null) {
          cancelAnimationFrame(frame)
          frame = null
        }
        if (visible) refresh()
      })
    : null
  const resizeObserver = supported ? new window.ResizeObserver(refresh) : null
  const themeObserver =
    typeof window.MutationObserver === 'function'
      ? new window.MutationObserver(refresh)
      : null
  themeObserver?.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['class'],
  })
  observer?.observe(sea ? cinema : canvas)
  resizeObserver?.observe(canvas)
  if (sea && film) {
    resizeObserver?.observe(sea)
    try {
      tide = createTide(sea, label, refresh)
    } catch {
      // A constrained GPU must not interfere with sign-in or the CPU poster.
      delete sea.dataset.ready
    }
  }
  cinema.addEventListener('pointermove', move, { passive: true })
  cinema.addEventListener('pointerdown', move, { passive: true })
  cinema.addEventListener('pointerleave', leave)
  cinema.addEventListener('pointerup', leave)
  cinema.addEventListener('pointercancel', leave)
  cinema.addEventListener('touchstart', touch, { passive: true })
  cinema.addEventListener('touchmove', touch, { passive: true })
  cinema.addEventListener('touchend', leave)
  cinema.addEventListener('touchcancel', leave)
  window.addEventListener('resize', refresh, { passive: true })
  document.addEventListener('visibilitychange', visibility)
  reduced.addEventListener('change', preference)
  toggle?.addEventListener('click', pause)
  controls()
  if (supported) schedule()
  else if (film) render(0)
  return () => {
    disposed = true
    if (frame !== null) cancelAnimationFrame(frame)
    observer?.disconnect()
    resizeObserver?.disconnect()
    themeObserver?.disconnect()
    tide?.dispose()
    film?.dispose()
    cinema.removeEventListener('pointermove', move)
    cinema.removeEventListener('pointerdown', move)
    cinema.removeEventListener('pointerleave', leave)
    cinema.removeEventListener('pointerup', leave)
    cinema.removeEventListener('pointercancel', leave)
    cinema.removeEventListener('touchstart', touch)
    cinema.removeEventListener('touchmove', touch)
    cinema.removeEventListener('touchend', leave)
    cinema.removeEventListener('touchcancel', leave)
    window.removeEventListener('resize', refresh)
    document.removeEventListener('visibilitychange', visibility)
    reduced.removeEventListener('change', preference)
    toggle?.removeEventListener('click', pause)
    if (toggle) toggle.hidden = true
    delete root.dataset.motion
  }
}
