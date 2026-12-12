/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { motion } from 'motion/react'

import { useMediaQuery } from '@/hooks/use-media-query'
import { MOTION_TRANSITION } from '@/lib/motion'

/** Only the marker travels. Selection, focus and hit targets stay on the link. */
export function ConsoleNavigationMarker({
  selectionId,
  surface,
}: {
  selectionId: string
  surface: 'sidebar' | 'dock'
}) {
  const canAnimate = useMediaQuery('(prefers-reduced-motion: no-preference)')
  const marker = {
    'aria-hidden': true,
    'data-console-selection': surface,
    className:
      surface === 'dock'
        ? 'bg-primary pointer-events-none absolute -top-1 h-0.5 w-5 rounded-full'
        : 'bg-sidebar-primary-foreground pointer-events-none absolute inset-y-[30%] start-1 w-0.5 rounded-full',
  }

  if (!canAnimate) return <i {...marker} />

  return (
    <motion.i
      {...marker}
      initial={false}
      layoutId={selectionId}
      layout='position'
      transition={MOTION_TRANSITION.default}
    />
  )
}
