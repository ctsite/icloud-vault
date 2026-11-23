/**
 * Parts the album pages share: a cover picture, an account's mark and the
 * breadcrumb.
 */
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import type { AccountSummary, AlbumCover } from '@/api/types'
import { Avatar } from '@/components/ui/avatar'
import { cn } from '@/lib/utils'

/**
 * A cover: the item's thumbnail at a width that suits the tile, on its
 * colour while it loads; an empty album shows the muted surface.
 */
export function CoverImage({
  cover,
  sizes,
  className,
}: {
  cover: AlbumCover | null | undefined
  /** The tile's width in CSS (`sizes`), so the browser picks a thumbnail. */
  sizes: string
  className?: string
}) {
  const thumb = cover?.thumb
  return (
    <span
      aria-hidden="true"
      className={cn('block overflow-hidden bg-muted', className)}
      style={cover ? { backgroundColor: cover.color } : undefined}
    >
      {thumb ? (
        <img
          alt=""
          loading="lazy"
          decoding="async"
          className="size-full object-cover"
          src={`${thumb.url}?w=${thumb.widths[1] ?? thumb.widths[0] ?? 320}`}
          srcSet={thumb.widths.map((w) => `${thumb.url}?w=${w} ${w}w`).join(', ')}
          sizes={sizes}
        />
      ) : null}
    </span>
  )
}

/** The account an album comes from, as its owner's small avatar. */
export function AccountMark({
  account,
  className,
}: {
  account: AccountSummary | undefined
  className?: string
}) {
  if (!account) return null
  return (
    <Avatar
      size="sm"
      name={account.owner.displayName}
      colorIndex={account.owner.avatarColor}
      className={cn('size-[18px] text-[10px]', className)}
    />
  )
}

/** Albums › Folder › …: the way back up, the last part the current page. */
export function Breadcrumb({
  trail,
  current,
}: {
  trail: { to: string; label: string }[]
  current: ReactNode
}) {
  const { t } = useTranslation()
  return (
    <nav aria-label={t('Breadcrumb')} className="text-sm text-muted-foreground">
      <ol className="flex flex-wrap items-center gap-1.5">
        {trail.map((step) => (
          <li key={step.to} className="flex items-center gap-1.5">
            <Link
              to={step.to}
              className="text-primary underline decoration-1 underline-offset-[3px]"
            >
              {step.label}
            </Link>
            <span aria-hidden="true">›</span>
          </li>
        ))}
        <li aria-current="page" className="min-w-0 truncate">
          {current}
        </li>
      </ol>
    </nav>
  )
}
