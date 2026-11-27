/**
 * An album's second toolbar under the top bar (desktops): where the album
 * is (Albums › … › the album) and its tools (the tile size, Select,
 * Download the album). Phones put a way back at the top left and the tools
 * at the top right, in place of the avatar.
 */
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import {
  AlbumIcon,
  ChevronLeftIcon,
  GridLargeIcon,
  GridMediumIcon,
  GridSmallIcon,
} from '@/components/icons/icons'
import { BelowTopBar, PhoneTopLeft } from '@/components/shell/library-shell'
import { SegmentedControl } from '@/components/ui/segmented'
import type { GridSize } from '@/features/library/photo-grid'

/** The tile sizes, as on the timeline. */
export function TileSizes({
  size,
  onChange,
}: {
  size: GridSize
  onChange: (size: GridSize) => void
}) {
  const { t } = useTranslation()
  return (
    <SegmentedControl<GridSize>
      aria-label={t('Tile size')}
      value={size}
      onValueChange={onChange}
      options={[
        { value: 'small', label: <GridSmallIcon size={16} />, ariaLabel: t('Small tiles') },
        { value: 'medium', label: <GridMediumIcon size={16} />, ariaLabel: t('Medium tiles') },
        { value: 'large', label: <GridLargeIcon size={16} />, ariaLabel: t('Large tiles') },
      ]}
    />
  )
}

/** A thin line between groups of controls on glass. */
export function GlassDivider() {
  return <span aria-hidden="true" className="mx-1 h-6 w-px shrink-0 bg-glass-stroke" />
}

export function AlbumToolbar({
  trail,
  current,
  children,
}: {
  trail: { to: string; label: string }[]
  current: string
  /** The tools on the right. */
  children?: ReactNode
}) {
  const { t } = useTranslation()
  return (
    <BelowTopBar>
      <div className="glass pointer-events-auto flex min-h-[52px] flex-wrap items-center gap-1 rounded-[26px] p-1.5 pl-4">
        <nav aria-label={t('Breadcrumb')} className="min-w-0 flex-[1_1_240px]">
          <ol className="m-0 flex list-none items-center gap-1.5 p-0 text-[14px] font-semibold text-glass-foreground">
            {trail.map((step, i) => (
              <li key={step.to} className="flex shrink-0 items-center gap-1.5">
                <Link
                  to={step.to}
                  className="inline-flex min-h-9 items-center gap-1.5 rounded-full hover:underline"
                >
                  {i === 0 ? <AlbumIcon size={18} /> : null}
                  {step.label}
                </Link>
                <span aria-hidden="true" className="text-glass-muted-foreground">
                  ›
                </span>
              </li>
            ))}
            <li aria-current="page" className="min-w-0 truncate">
              {current}
            </li>
          </ol>
        </nav>
        {children ? <div className="flex flex-wrap items-center gap-1">{children}</div> : null}
      </div>
    </BelowTopBar>
  )
}

/** A phone's way back to the level above, at the top left. */
export function PhoneBack({ to, label }: { to: string; label: string }) {
  return (
    <PhoneTopLeft>
      <Link
        to={to}
        className="glass inline-flex h-12 min-w-0 items-center gap-0.5 rounded-full pr-4 pl-2 text-[15px] font-semibold"
      >
        <ChevronLeftIcon size={24} className="shrink-0" />
        <span className="truncate">{label}</span>
      </Link>
    </PhoneTopLeft>
  )
}
