import type { ComponentProps, ReactNode } from 'react'

import type { Tone } from './status'

import {
  AlertCircleIcon,
  CheckCircleIcon,
  InfoCircleIcon,
  KeyIcon,
  SyncIcon,
} from '@/components/icons/icons'
import { cn } from '@/lib/utils'

type AlertTone = Exclude<Tone, 'off'> | 'info' | 'neutral'

const toneClass: Record<AlertTone, string> = {
  info: 'bg-st-sync-bg [&>svg]:text-st-sync',
  sync: 'bg-st-sync-bg [&>svg]:text-st-sync',
  warn: 'bg-st-warn-bg [&>svg]:text-st-warn',
  err: 'bg-st-err-bg [&>svg]:text-st-err',
  ok: 'bg-st-ok-bg [&>svg]:text-st-ok',
  neutral: 'bg-muted [&>svg]:text-muted-foreground',
}

const defaultIcon: Record<AlertTone, ReactNode> = {
  info: <InfoCircleIcon />,
  sync: <SyncIcon />,
  warn: <KeyIcon />,
  err: <AlertCircleIcon />,
  ok: <CheckCircleIcon />,
  neutral: <InfoCircleIcon />,
}

export interface AlertProps extends ComponentProps<'div'> {
  tone: AlertTone
  /** Overrides the tone's icon; pass `null` for none. */
  icon?: ReactNode
}

/** A tinted notice with an icon (no side stripe), at the top of the page it concerns. */
export function Alert({ tone, icon, className, children, ...props }: AlertProps) {
  return (
    <div
      className={cn(
        'flex items-start gap-3 rounded-xl px-4 py-3.5 text-[14px] leading-[22px] text-foreground',
        '[&>svg]:mt-px',
        toneClass[tone],
        className,
      )}
      {...props}
    >
      {icon === undefined ? defaultIcon[tone] : icon}
      {children}
    </div>
  )
}
