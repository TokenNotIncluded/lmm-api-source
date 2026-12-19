/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { createTide } from './home-tide'

// One surface, one clock. Hidden, paused and reduced-motion views only
// repaint when their size or colour scheme actually changes.
export function mountHomeMotion(root: HTMLElement, renderer = createTide) {
  const cinema = root.querySelector<HTMLElement>('[data-cinema]')
  const canvas = root.querySelector<HTMLCanvasElement>('canvas[data-tide]')
  if (!cinema || !canvas) return () => {}
  const toggle = root.querySelector<HTMLButtonElement>('[data-motion-toggle]')
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)')
  const supported =
    typeof window.IntersectionObserver === 'function' &&
    typeof window.ResizeObserver === 'function'
  const connection = (
    navigator as Navigator & { connection?: { saveData?: boolean } }
  ).connection
  let paused = connection?.saveData === true
  let disposed = false,
    visible = true,
    dirty = true
  let frame: number | null = null,
    last = 0
  let tide: ReturnType<typeof renderer> = null
  function controls() {
    root.dataset.motion =
      !tide || !supported
        ? 'static'
        : reduced.matches
          ? 'reduced'
          : paused
            ? 'paused'
            : 'playing'
    if (!toggle) return
    toggle.hidden = !tide || !supported || reduced.matches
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
    const label = toggle.querySelector(
      paused ? '[data-play-label]' : '[data-pause-label]'
    )
    if (label?.id) toggle.setAttribute('aria-labelledby', label.id)
    toggle.setAttribute('aria-label', label?.textContent ?? '')
  }
  function schedule() {
    if (tide && frame === null && !disposed && visible && !document.hidden) {
      frame = requestAnimationFrame(render)
    }
  }
  function refresh() {
    dirty = true
    schedule()
  }
  function render(now: number) {
    frame = null
    if (!tide || disposed || document.hidden || !visible) return
    const still = paused || reduced.matches || !supported
    const elapsed = last ? Math.min(100, now - last) : 1000 / 60
    if (!dirty && elapsed < 15) {
      schedule()
      return
    }
    last = now
    tide.draw(elapsed / 1000, still, dirty)
    dirty = false
    if (!still) schedule()
  }
  function cancel() {
    if (frame !== null) cancelAnimationFrame(frame)
    frame = null
    last = 0
  }
  function visibility() {
    cancel()
    if (visible && !document.hidden) refresh()
  }
  function preference() {
    controls()
    last = 0
    refresh()
  }
  function pause() {
    paused = !paused
    preference()
  }
  function pluck(event: PointerEvent) {
    if (
      !event.isPrimary ||
      event.button !== 0 ||
      !visible ||
      document.hidden ||
      paused ||
      reduced.matches ||
      !supported
    ) {
      return
    }
    if (
      (event.target as Element | null)?.closest?.(
        'button,a,input,textarea,select,[contenteditable]'
      )
    ) {
      return
    }
    tide?.pluck(event.clientX, event.clientY)
  }
  function lost() {
    cancel()
    tide?.dispose()
    tide = null
    controls()
  }
  tide = renderer(
    canvas,
    root.querySelector('h1')?.textContent ?? 'LMM API',
    refresh
  )
  controls()
  if (!tide) {
    return () => {
      delete root.dataset.motion
    }
  }
  if (!supported) {
    render(0)
    return () => {
      tide?.dispose()
      delete root.dataset.motion
    }
  }
  const observer = new window.IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting
    visibility()
  })
  const resize = new window.ResizeObserver(refresh)
  const theme =
    typeof window.MutationObserver === 'function'
      ? new window.MutationObserver(refresh)
      : null
  observer.observe(cinema)
  resize.observe(canvas)
  theme?.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['class'],
  })
  cinema.addEventListener('pointerdown', pluck, { passive: true })
  canvas.addEventListener('contextlost', lost)
  window.addEventListener('resize', refresh, { passive: true })
  document.addEventListener('visibilitychange', visibility)
  reduced.addEventListener('change', preference)
  toggle?.addEventListener('click', pause)
  schedule()
  return () => {
    disposed = true
    cancel()
    observer.disconnect()
    resize.disconnect()
    theme?.disconnect()
    cinema.removeEventListener('pointerdown', pluck)
    canvas.removeEventListener('contextlost', lost)
    window.removeEventListener('resize', refresh)
    document.removeEventListener('visibilitychange', visibility)
    reduced.removeEventListener('change', preference)
    toggle?.removeEventListener('click', pause)
    tide?.dispose()
    if (toggle) toggle.hidden = true
    delete root.dataset.motion
  }
}
