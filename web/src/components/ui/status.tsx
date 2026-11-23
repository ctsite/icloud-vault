import type { ComponentProps, ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import type { AccountStatus } from '@/api/types'
import { statusLabel } from '@/i18n/labels'
import { cn } from '@/lib/utils'

/** The five status colours; also used for alerts and system states. */
export type Tone = 'ok' | 'sync' | 'warn' | 'err' | 'off'

export const toneFor: Record<AccountStatus, Tone> = {
  new: 'sync',
  ok: 'ok',
  syncing: 'sync',
  needs_reauth: 'warn',
  error: 'err',
  disabled: 'off',
}

const pillTone: Record<Tone, string> = {
  ok: 'bg-st-ok-bg text-st-ok',
  sync: 'bg-st-sync-bg text-st-sync',
  warn: 'bg-st-warn-bg text-st-warn',
  err: 'bg-st-err-bg text-st-err',
  off: 'bg-st-off-bg text-st-off',
}

export const dotTone: Record<Tone, string> = {
  ok: 'bg-st-ok-dot',
  sync: 'bg-st-sync-dot',
  warn: 'bg-st-warn-dot',
  err: 'bg-st-err-dot',
  off: 'bg-st-off-dot',
}

export function Dot({ tone, className, ...props }: ComponentProps<'span'> & { tone?: Tone }) {
  return (
    <span
      className={cn('inline-block size-2 shrink-0 rounded-full', tone && dotTone[tone], className)}
      {...props}
    />
  )
}

export interface PillProps extends ComponentProps<'span'> {
  tone: Tone
  size?: 'default' | 'lg'
  children: ReactNode
}

/** A status label: always a dot and words, never colour alone. */
export function Pill({ tone, size = 'default', className, children, ...props }: PillProps) {
  return (
    <span
      className={cn(
        'inline-flex items-center gap-1.5 rounded-full font-semibold leading-none whitespace-nowrap',
        size === 'lg' ? 'h-7 pr-3 pl-2.5 text-[13.5px]' : 'h-6 pr-2.5 pl-2 text-[12.5px]',
        pillTone[tone],
        className,
      )}
      {...props}
    >
      <Dot tone={tone} aria-hidden="true" />
      {children}
    </span>
  )
}

/** The status of an iCloud account, with the words the whole product uses. */
export function StatusPill({
  status,
  size,
  className,
}: {
  status: AccountStatus
  size?: 'default' | 'lg'
  className?: string
}) {
  const { t } = useTranslation()
  return (
    <Pill tone={toneFor[status]} size={size} className={className}>
      {statusLabel(t, status)}
    </Pill>
  )
}
