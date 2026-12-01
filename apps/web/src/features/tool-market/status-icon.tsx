/*
Copyright (C) 2026 LIghtJUNction
SPDX-License-Identifier: AGPL-3.0-or-later
*/
import {
  CheckCircle2,
  CircleDashed,
  CircleX,
  Clock,
  PauseCircle,
  XCircle,
  type LucideIcon,
} from 'lucide-react'

type StatusTone = { icon: LucideIcon; className: string }

const success: StatusTone = { icon: CheckCircle2, className: 'text-success' }
const warning: StatusTone = { icon: Clock, className: 'text-warning' }
const failure: StatusTone = { icon: XCircle, className: 'text-destructive' }
const paused: StatusTone = {
  icon: PauseCircle,
  className: 'text-muted-foreground',
}
const cancelled: StatusTone = {
  icon: CircleX,
  className: 'text-muted-foreground',
}
const unknown: StatusTone = {
  icon: CircleDashed,
  className: 'text-muted-foreground',
}

const STATUS_TONES: Record<string, StatusTone> = {
  published: success,
  settled: success,
  succeeded: success,
  released: success,
  pending: warning,
  reserved: warning,
  held: warning,
  running: warning,
  awaiting_confirmation: warning,
  paused,
  suspended: paused,
  rejected: failure,
  failed: failure,
  cancelled,
}

/** A small icon paired with the status text, so state reads at a glance. */
export function MarketStatusIcon({ value }: { value: string }) {
  const { icon: Icon, className } = STATUS_TONES[value] ?? unknown
  return (
    <Icon aria-hidden='true' className={`${className} size-3.5 shrink-0`} />
  )
}
