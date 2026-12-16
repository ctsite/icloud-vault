/**
 * The pieces the overview's disks and the vault page's space share: the
 * disk's tile and paths, the estimate, the stacked bar and its legend, the
 * line with what can be done, and an account's 30 days as a line.
 */
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import {
  kindLook,
  kindName,
  sparkline,
  type DiskTone,
  type Estimate,
  type Segment,
  type UseKind,
} from './text'

import { DiskIcon, InfoCircleIcon } from '@/components/icons/icons'
import { Pill } from '@/components/ui/status'
import { formatBytes } from '@/lib/format'
import { cn } from '@/lib/utils'

/** The disk icon on a muted tile, beside the paths. */
export function DiskTile() {
  return (
    <span
      aria-hidden="true"
      className="grid size-9 flex-none place-items-center rounded-[10px] bg-muted text-foreground"
    >
      <DiskIcon size={18} />
    </span>
  )
}

/** A path on the disk, as a small monospace tag. */
export function PathTag({ path }: { path: string }) {
  return (
    <span className="inline-flex h-7 max-w-full items-center truncate rounded-lg bg-muted px-2.5 font-mono text-[13px] leading-none">
      {path}
    </span>
  )
}

/** The disk's tile, its paths, and its state when it is almost full or full. */
export function DiskPaths({ paths, tone }: { paths: readonly string[]; tone: DiskTone }) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5">
      <DiskTile />
      {paths.map((path) => (
        <PathTag key={path} path={path} />
      ))}
      {/* A folder on a disk of its own whose path the reader is not shown. */}
      {paths.length === 0 ? (
        <span className="text-sm text-muted-foreground">{t('Another disk')}</span>
      ) : null}
      {tone === 'err' ? (
        <Pill tone="err">{t('Full', { context: 'disk' })}</Pill>
      ) : tone === 'warn' ? (
        <Pill tone="warn">{t('Almost full')}</Pill>
      ) : null}
    </div>
  )
}

const figureTone: Record<Exclude<DiskTone, null>, string> = {
  warn: 'text-st-warn',
  err: 'text-st-err',
}

/** How long the disk lasts (or its free space): right-aligned beside the paths, or under them. */
export function EstimateBlock({
  estimate,
  align,
  className,
}: {
  estimate: Estimate
  align: 'end' | 'start'
  className?: string
}) {
  return (
    <div
      className={cn(
        'flex min-w-0 flex-col gap-0.5',
        align === 'end' ? 'items-end text-right' : 'items-start text-left',
        className,
      )}
    >
      <p className="text-cap text-muted-foreground">{estimate.label}</p>
      <p
        className={cn(
          'text-figure whitespace-nowrap',
          estimate.tone ? figureTone[estimate.tone] : undefined,
        )}
      >
        {estimate.figure}
      </p>
      {estimate.note ? (
        <p className="text-cap text-muted-foreground tabular-nums">{estimate.note}</p>
      ) : null}
    </div>
  )
}

/** The bar: the parts with something in them, the free space as the track. */
export function UseBar({
  parts,
  label,
  className,
}: {
  parts: readonly Segment[]
  label: string
  className?: string
}) {
  return (
    <div
      role="img"
      aria-label={label}
      className={cn('flex gap-[2px] overflow-hidden rounded-full bg-muted-2', className)}
    >
      {parts.map((part) => (
        <i
          key={part.kind}
          className={cn('block h-full flex-none', kindLook[part.kind])}
          style={{ width: `${part.width}%` }}
        />
      ))}
    </div>
  )
}

/** A swatch of a kind, as in the bar; the free space is the track with a thin edge. */
export function Swatch({ kind }: { kind: UseKind | 'free' }) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        'inline-block size-2.5 flex-none rounded-[3px]',
        kind === 'free' ? 'bg-muted-2 shadow-[inset_0_0_0_1px_var(--input)]' : kindLook[kind],
      )}
    />
  )
}

/**
 * The names of the bar's parts, with their sizes when given. Desktops: one
 * line that wraps; phones: one kind a line, the sizes aligned right.
 */
export function Legend({
  items,
  table = false,
}: {
  items: readonly { kind: UseKind | 'free'; bytes?: number }[]
  table?: boolean
}) {
  const { t } = useTranslation()
  return (
    <ul
      className={cn(
        'm-0 list-none p-0 text-[13.5px] leading-5 tabular-nums',
        table ? 'grid grid-cols-1 gap-1' : 'flex flex-wrap gap-x-[22px] gap-y-1.5',
      )}
    >
      {items.map((item) => (
        <li key={item.kind} className="flex items-center gap-2 whitespace-nowrap">
          <Swatch kind={item.kind} />
          <span className={cn(table && 'flex-1')}>
            {item.kind === 'free' ? t('Free space') : kindName(t, item.kind)}
          </span>
          {item.bytes === undefined ? null : (
            <span className={table ? 'text-foreground' : 'text-muted-foreground'}>
              {formatBytes(item.bytes)}
            </span>
          )}
        </li>
      ))}
    </ul>
  )
}

/** A line under the bar with an info icon: what can be done, and where. */
export function TipLine({
  children,
  link,
  muted = false,
}: {
  children: ReactNode
  link?: { to: string; label: string } | null
  /** The vault page's note under the accounts is quieter than a disk's tip. */
  muted?: boolean
}) {
  return (
    <p
      className={cn(
        'flex items-start gap-2.5 text-cap',
        muted ? 'text-muted-foreground' : 'text-foreground',
      )}
    >
      <InfoCircleIcon size={16} className="mt-0.5 flex-none text-muted-foreground" />
      <span className="min-w-0">
        {children}
        {link ? (
          <>
            {' '}
            <Link
              to={link.to}
              className="whitespace-nowrap text-primary underline decoration-1 underline-offset-[3px]"
            >
              {link.label}
            </Link>
          </>
        ) : null}
      </span>
    </p>
  )
}

/**
 * An account's growth over the last 30 days: one line, a dot at today, no
 * axes; scaled on its own, as only its shape counts.
 */
export function Sparkline({
  values,
  width,
  height,
  label,
  className,
}: {
  values: readonly number[]
  width: number
  height: number
  label: string
  className?: string
}) {
  const spark = sparkline(values, width, height)
  return (
    <svg
      role="img"
      aria-label={label}
      viewBox={`0 0 ${width} ${height}`}
      width={width}
      height={height}
      className={cn(
        'block flex-none overflow-visible fill-none stroke-primary [stroke-linecap:round] [stroke-linejoin:round] [stroke-width:1.75]',
        className,
      )}
    >
      {spark ? (
        <>
          <path d={spark.d} />
          <circle
            cx={spark.x}
            cy={spark.y}
            r={3}
            className="fill-primary stroke-card [stroke-width:2]"
          />
        </>
      ) : null}
    </svg>
  )
}
