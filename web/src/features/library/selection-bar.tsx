/**
 * The bar of selection mode: leave it, how many are chosen and of which
 * kinds, deselect all, and the page's actions. On desktops it takes the
 * place of the top bar; on phones it heads the page, with the actions in a
 * bar above the tab bar. `LibraryActions` are the timeline's actions (remove
 * from the vault, download), for any page that offers the same.
 */
import { useEffect, useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { downloadArchive, useDownloadEstimate } from '@/api/downloads'
import { errorMessage } from '@/api/errors'
import { useAccounts, useCurrentUser } from '@/api/queries'
import { canRemove } from '@/api/trash'
import type { ArchiveVariant, AssetSummary } from '@/api/types'
import {
  ChevronDownIcon,
  CloseIcon,
  DownloadIcon,
  FileIcon,
  PhotoIcon,
  TrashIcon,
} from '@/components/icons/icons'
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Button } from '@/components/ui/button'
import { toast } from '@/components/ui/toast'
import { Tooltip } from '@/components/ui/tooltip'
import { joinNames } from '@/i18n/labels'
import { formatBytes, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

import { summarize, type GridSelection } from './grid/selection'
import { RemoveFromVaultDialog } from './remove-dialog'

/** Most items one archive holds, and one removal takes (docs/api/viewer.md, trash.md). */
export const downloadLimit = 5_000
export const removeLimit = 10_000

/** "9 photos, 2 videos, 1 Live Photo": the kinds that are there. */
function kindsText(t: ReturnType<typeof useTranslation>['t'], items: Iterable<AssetSummary>) {
  const { photos, videos, live } = summarize(items)
  const parts: string[] = []
  if (photos) {
    parts.push(
      t('{n} photos', {
        count: photos,
        n: formatNumber(photos),
        context: 'kind',
        defaultValue_one: '{n} photo',
      }),
    )
  }
  if (videos) {
    parts.push(
      t('{n} videos', { count: videos, n: formatNumber(videos), defaultValue_one: '{n} video' }),
    )
  }
  if (live) {
    parts.push(
      t('{n} Live Photos', {
        count: live,
        n: formatNumber(live),
        defaultValue_one: '{n} Live Photo',
      }),
    )
  }
  return parts.reduce((joined, part) => t('{counts}, {count}', { counts: joined, count: part }))
}

export interface SelectionBarProps {
  selection: GridSelection
  /** The page's actions for the chosen items (secondary first, the primary last). */
  actions?: ReactNode
}

/** While a selection bar is up, <html> says so: the phone's tab bar steps aside for it. */
function useSelectingMark() {
  useEffect(() => {
    const root = document.documentElement
    root.dataset.selecting = ''
    return () => {
      delete root.dataset.selecting
    }
  }, [])
}

export function SelectionBar({ selection, actions }: SelectionBarProps) {
  const { t } = useTranslation()
  const count = selection.count
  return (
    <SelectionBarView
      count={count}
      detail={count > 0 ? kindsText(t, selection.items.values()) : t('Choose photos and videos')}
      onExit={selection.exit}
      onClear={selection.clear}
      actions={actions}
    />
  )
}

export interface SelectionBarViewProps {
  count: number
  /** The line under the count: what is chosen, or what to do. */
  detail: string
  onExit: () => void
  onClear: () => void
  actions?: ReactNode
}

/** The selection bar itself, for any list: photos, files. */
export function SelectionBarView({
  count,
  detail,
  onExit,
  onClear,
  actions,
}: SelectionBarViewProps) {
  useSelectingMark()
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const title = t('{n} selected', { n: formatNumber(count) })
  const kinds = detail
  const leave = (
    <Button variant="on-glass" size="icon-glass" aria-label={t('Leave selection')} onClick={onExit}>
      <CloseIcon />
    </Button>
  )
  const deselect =
    count > 0 ? (
      <Button variant="on-glass" className="h-11 px-3" onClick={onClear}>
        {t('Deselect all')}
      </Button>
    ) : null

  if (desktop) {
    return (
      // A capsule of glass floating at the bottom, in the middle; the page stays where it was.
      <div
        role="toolbar"
        aria-label={t('Selection')}
        className="glass fixed bottom-5 left-1/2 z-[31] flex max-w-[calc(100vw-40px)] -translate-x-1/2 flex-wrap items-center gap-x-2 gap-y-1 rounded-[28px] py-1.5 pr-1.5 pl-1.5"
      >
        {leave}
        <div className="flex min-w-0 flex-col pr-2 leading-tight">
          <p className="text-sm font-semibold tabular-nums" aria-live="polite">
            {title}
          </p>
          <span className="truncate text-cap text-glass-muted-foreground tabular-nums">
            {kinds}
          </span>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          {deselect}
          {actions}
        </div>
      </div>
    )
  }
  return (
    // Phones: two rows over where the tab bar was (it steps aside meanwhile).
    <div
      role="toolbar"
      aria-label={t('Selection')}
      className="glass fixed inset-x-3 bottom-[max(22px,env(safe-area-inset-bottom))] z-[31] flex flex-col gap-1 rounded-[28px] p-1.5"
    >
      <div className="flex items-center gap-1">
        {leave}
        <div className="flex min-w-0 flex-1 flex-col leading-tight">
          <p className="text-sm font-semibold tabular-nums" aria-live="polite">
            {title}
          </p>
          <span className="truncate text-cap text-glass-muted-foreground tabular-nums">
            {kinds}
          </span>
        </div>
        {deselect}
      </div>
      {actions ? (
        <div className="flex items-stretch gap-1.5 [&>*]:min-w-0 [&>*]:flex-1">{actions}</div>
      ) : null}
    </div>
  )
}

/**
 * Download, as a menu (as designed): one ZIP of the web
 * versions or of the originals, each with its size, and whether the Live
 * Photo videos go in too. Only a copy: nothing changes in the vault or iCloud.
 */
function DownloadChoice({
  count,
  ids,
  lives,
  withLive,
  onWithLive,
  disabled,
  busy,
  describedBy,
  className,
  onChoose,
}: {
  count: number
  ids: readonly string[]
  lives: number
  withLive: boolean
  onWithLive: (on: boolean) => void
  disabled: boolean
  busy: boolean
  describedBy: string | undefined
  className: string | undefined
  onChoose: (variant: ArchiveVariant) => void
}) {
  const { t, i18n } = useTranslation()
  const [open, setOpen] = useState(false)
  const estimate = useDownloadEstimate(ids, open).data
  const size = (bytes: number | undefined) =>
    bytes === undefined
      ? null
      : t('About {size}', {
          size: formatBytes(
            bytes + (lives > 0 && withLive ? (estimate?.liveVideos ?? 0) : 0),
            i18n.language,
          ),
        })
  const choice = (
    variant: ArchiveVariant,
    icon: ReactNode,
    title: string,
    description: string,
    bytes: number | undefined,
  ) => (
    <DropdownMenuItem className="max-md:min-h-11" onSelect={() => onChoose(variant)}>
      {icon}
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="font-semibold">{title}</span>
        <span className="text-cap text-muted-foreground">{description}</span>
      </span>
      <span className="text-cap text-muted-foreground tabular-nums">{size(bytes)}</span>
    </DropdownMenuItem>
  )
  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger asChild>
        <Button
          variant="primary"
          className={className}
          disabled={disabled}
          aria-describedby={describedBy}
        >
          <DownloadIcon />
          {busy ? t('Preparing the download…') : t('Download')}
          <ChevronDownIcon size={16} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-[340px] max-w-[calc(100vw-32px)]">
        <p className="px-2.5 pt-1 pb-1.5 text-cap text-muted-foreground">
          {t('{count} items go into one ZIP file', {
            count,
            defaultValue_one: '{count} item goes into one ZIP file',
          })}
        </p>
        {choice(
          'web',
          <PhotoIcon />,
          t('Web version'),
          t('JPEG and MP4, which any device opens'),
          estimate?.web,
        )}
        {choice(
          'original',
          <FileIcon />,
          t('Originals'),
          t('As in iCloud: HEIC, RAW, MOV'),
          estimate?.original,
        )}
        {lives > 0 ? (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuCheckboxItem
              className="max-md:min-h-11"
              checked={withLive}
              onCheckedChange={onWithLive}
              // Keep the menu open: this changes what the two choices download.
              onSelect={(event) => event.preventDefault()}
            >
              {t('Include the Live Photo videos')}
            </DropdownMenuCheckboxItem>
          </>
        ) : null}
        <p className="px-2.5 pt-1.5 pb-1 text-cap text-muted-foreground">
          {t('Only a copy is downloaded; nothing changes in the vault or in iCloud.')}
        </p>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/**
 * Remove from the vault (secondary, before Download, never in the danger
 * colour) and Download. Removing needs every chosen item's account to be the
 * user's own, or the user the super administrator; otherwise the button
 * stays, unavailable, with the reason.
 */
export function LibraryActions({ selection }: { selection: GridSelection }) {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  const navigate = useNavigate()
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items ?? []
  const [confirm, setConfirm] = useState(false)
  const [downloading, setDownloading] = useState(false)
  const [withLive, setWithLive] = useState(true)
  const [failure, setFailure] = useState<string | null>(null)
  const reasonId = useId()
  const items = [...selection.items.values()]
  const count = items.length
  const lives = items.filter((item) => item.flags.includes('live')).length

  const readOnly = new Set<string>()
  for (const item of items) {
    const account = accounts.find((a) => a.id === item.accountId)
    // The super administrator may remove even where they are only a viewer.
    if (!canRemove(account?.access, user.role)) readOnly.add(account?.name ?? item.accountId)
  }
  const removeReason =
    count === 0
      ? null
      : readOnly.size > 0
        ? t('You can only view {accounts}, so their photos can’t be removed from the vault.', {
            accounts: joinNames(i18n.language, [...readOnly]),
          })
        : count > removeLimit
          ? t('Up to {n} items can be removed at once.', { n: formatNumber(removeLimit) })
          : null
  const downloadReason =
    count > downloadLimit
      ? t('Up to {n} items can be downloaded at once.', { n: formatNumber(downloadLimit) })
      : null
  const reason = removeReason ?? downloadReason

  const remove = (
    <Button
      variant="secondary"
      className={cn(!desktop && 'h-11 flex-1')}
      aria-disabled={count === 0 || removeReason !== null ? true : undefined}
      aria-describedby={removeReason ? reasonId : undefined}
      onClick={() => {
        if (count > 0 && removeReason === null) setConfirm(true)
      }}
    >
      <TrashIcon />
      {t('Remove from the vault')}
    </Button>
  )
  const start = (variant: ArchiveVariant) => {
    setFailure(null)
    setDownloading(true)
    downloadArchive(
      items.map((item) => item.id),
      { variant, liveVideos: lives > 0 && withLive },
    )
      .catch((error: unknown) => setFailure(errorMessage(t, error)))
      .finally(() => setDownloading(false))
  }
  const download = (
    <DownloadChoice
      count={count}
      ids={items.map((item) => item.id)}
      lives={lives}
      withLive={withLive}
      onWithLive={setWithLive}
      disabled={count === 0 || downloadReason !== null || downloading}
      busy={downloading}
      describedBy={downloadReason ? reasonId : undefined}
      className={cn(!desktop && 'h-11 flex-1')}
      onChoose={start}
    />
  )
  const note = failure ?? reason
  return (
    <>
      {desktop ? (
        <>
          {removeReason ? <Tooltip content={removeReason}>{remove}</Tooltip> : remove}
          {download}
          {note ? (
            <p
              id={reasonId}
              role={failure ? 'alert' : undefined}
              className={cn('w-full text-right text-cap', failure ? 'text-st-err' : 'sr-only')}
            >
              {note}
            </p>
          ) : null}
        </>
      ) : (
        <>
          {note ? (
            <p
              id={reasonId}
              role={failure ? 'alert' : undefined}
              className={cn('text-cap', failure ? 'text-st-err' : 'text-muted-foreground')}
            >
              {note}
            </p>
          ) : null}
          <div className="flex gap-2">
            {remove}
            {download}
          </div>
        </>
      )}
      <RemoveFromVaultDialog
        items={items}
        open={confirm}
        onOpenChange={setConfirm}
        onRemoved={(result) => {
          selection.exit()
          toast({
            title: t('{count} items moved to the trash', {
              count: result.removed,
              defaultValue_one: '{count} item moved to the trash',
            }),
            action: {
              label: t('Open the trash'),
              altText: t('Open the trash'),
              onClick: () => void navigate('/trash'),
            },
          })
        }}
      />
    </>
  )
}
