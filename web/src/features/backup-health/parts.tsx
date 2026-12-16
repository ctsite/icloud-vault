/** Small pieces of backup health shared by every page that shows it. */
import type { ComponentProps } from 'react'
import { useTranslation } from 'react-i18next'

import { healthTitle, healthShortTitle, healthTone } from './text'

import type { BackupHealth, BackupHealthState } from '@/api/types'
import {
  HealthCheckingIcon,
  HealthLostIcon,
  HealthOkIcon,
  HealthPausedIcon,
} from '@/components/icons/icons'
import { Dot, type Tone } from '@/components/ui/status'
import { cn } from '@/lib/utils'

const circleTone: Record<Tone, string> = {
  ok: 'bg-st-ok-bg text-st-ok',
  sync: 'bg-st-sync-bg text-st-sync',
  warn: 'bg-st-warn-bg text-st-warn',
  err: 'bg-st-err-bg text-st-err',
  off: 'bg-st-off-bg text-st-off',
}

/** The shield of a conclusion, drawn on the state's pale colour in a 44 px circle. */
export function HealthIcon({
  state,
  className,
  ...props
}: ComponentProps<'span'> & { state: BackupHealthState }) {
  const icon =
    state === 'ok' ? (
      <HealthOkIcon size={24} />
    ) : state === 'lost' ? (
      <HealthLostIcon size={24} />
    ) : state === 'disabled' ? (
      <HealthPausedIcon size={24} />
    ) : (
      <HealthCheckingIcon size={24} />
    )
  return (
    <span
      aria-hidden="true"
      className={cn(
        'inline-grid size-11 shrink-0 place-items-center rounded-full',
        circleTone[healthTone(state)],
        className,
      )}
      {...props}
    >
      {icon}
    </span>
  )
}

/**
 * An account's conclusion as a dot and its sentence: warning colour and bold
 * when files can no longer be retrieved, quiet when the account is turned off.
 */
export function HealthState({
  health,
  short = false,
  className,
}: {
  health: BackupHealth
  /** The administration overview's narrower column. */
  short?: boolean
  className?: string
}) {
  const { t } = useTranslation()
  const tone = healthTone(health.state)
  return (
    <span
      className={cn(
        'inline-flex min-w-0 items-start gap-2',
        health.state === 'lost' && 'font-semibold text-st-warn',
        health.state === 'disabled' && 'text-muted-foreground',
        className,
      )}
    >
      <Dot tone={tone} className="mt-[0.5lh] -translate-y-1/2" />
      <span className="min-w-0">
        {short ? healthShortTitle(t, health) : healthTitle(t, health)}
      </span>
    </span>
  )
}
