/**
 * The viewer's menus: downloads (each version, and all of them as one ZIP)
 * and "More actions" (removing from the vault, with its one-line note, or
 * the reason it is not allowed).
 */
import { useTranslation } from 'react-i18next'

import { downloadLabel } from './labels'

import { saveDownload } from '@/api/downloads'
import type { AssetDetail } from '@/api/types'
import {
  ChevronDownIcon,
  DownloadIcon,
  MoreIcon,
  PackageIcon,
  TrashIcon,
} from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { formatBytes } from '@/lib/format'
import { cn } from '@/lib/utils'

function DownloadItems({ detail }: { detail: AssetDetail }) {
  const { t, i18n } = useTranslation()
  return (
    <>
      {detail.downloads.map((option) => (
        <DropdownMenuItem
          key={option.variant}
          className="max-md:min-h-11"
          onSelect={() => saveDownload(option)}
        >
          <DownloadIcon />
          <span className="flex-1">{downloadLabel(t, option)}</span>
          {option.size !== null ? (
            <span className="text-cap text-muted-foreground tabular-nums">
              {formatBytes(option.size, i18n.language)}
            </span>
          ) : null}
        </DropdownMenuItem>
      ))}
      <DropdownMenuSeparator />
      <DropdownMenuItem className="max-md:min-h-11" onSelect={() => saveDownload(detail.archive)}>
        <PackageIcon />
        <span className="flex-1">{t('All of them (ZIP)')}</span>
      </DropdownMenuItem>
    </>
  )
}

export function DownloadMenu({
  detail,
  open,
  onOpenChange,
}: {
  detail: AssetDetail
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  return (
    <DropdownMenu open={open} onOpenChange={onOpenChange}>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" className={cn('gap-1.5', open && 'bg-white/12')}>
          <DownloadIcon />
          {t('Download')}
          <ChevronDownIcon size={16} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-[300px] max-w-[calc(100vw-32px)]">
        <DownloadItems detail={detail} />
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

export interface MoreMenuProps {
  detail: AssetDetail | undefined
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Removing is offered (not for items already in the trash). */
  removable: boolean
  /** The user may remove the item (its account's owner or the super administrator). */
  allowed: boolean
  trashDays: number
  onRemove: () => void
  /** Phones: the downloads are in this menu too. */
  withDownloads?: boolean
  touch?: boolean
}

export function MoreMenu({
  detail,
  open,
  onOpenChange,
  removable,
  allowed,
  trashDays,
  onRemove,
  withDownloads = false,
  touch = false,
}: MoreMenuProps) {
  const { t } = useTranslation()
  return (
    <DropdownMenu open={open} onOpenChange={onOpenChange}>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size={touch ? 'touch' : 'icon'}
          aria-label={t('More actions')}
          className={cn(open && 'bg-white/12')}
        >
          <MoreIcon size={touch ? 24 : 20} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-[300px] max-w-[calc(100vw-32px)]">
        {withDownloads && detail ? (
          <>
            <DropdownMenuLabel>{t('Download')}</DropdownMenuLabel>
            <DownloadItems detail={detail} />
            {removable ? <DropdownMenuSeparator /> : null}
          </>
        ) : null}
        {removable ? (
          <DropdownMenuItem
            aria-disabled={!allowed || undefined}
            className={cn('items-start max-md:min-h-11', !allowed && 'cursor-not-allowed')}
            onSelect={(event) => {
              if (!allowed) {
                event.preventDefault()
                return
              }
              onRemove()
            }}
          >
            <TrashIcon className={cn('mt-0.5', !allowed && 'opacity-60')} />
            <span className="flex flex-col">
              <span className={cn('font-semibold', !allowed && 'text-muted-foreground')}>
                {t('Remove from the vault')}
              </span>
              <span className="text-cap text-muted-foreground">
                {allowed
                  ? t('Goes to the trash for {days} days first; iCloud is not affected', {
                      days: trashDays,
                    })
                  : t(
                      "Only the account's owner or the super administrator can remove its photos from the vault.",
                    )}
              </span>
            </span>
          </DropdownMenuItem>
        ) : null}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
