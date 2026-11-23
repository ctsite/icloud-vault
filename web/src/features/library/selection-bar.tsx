/**
 * The bar of selection mode: leave it, how many are chosen and of which
 * kinds, deselect all, and the page's actions. On desktops it takes the
 * place of the top bar; on phones it heads the page, with the actions in a
 * bar above the tab bar. `LibraryActions` are the timeline's actions (remove
 * from the vault, download), for any page that offers the same.
 */
import { useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { downloadArchive } from '@/api/downloads'
import { errorMessage } from '@/api/errors'
import { useAccounts, useCurrentUser } from '@/api/queries'
import { canRemove } from '@/api/trash'
import type { AssetSummary } from '@/api/types'
import { CloseIcon, DownloadIcon, TrashIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { toast } from '@/components/ui/toast'
import { Tooltip } from '@/components/ui/tooltip'
import { joinNames } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'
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

export function SelectionBar({ selection, actions }: SelectionBarProps) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const count = selection.count
  const title = t('{n} selected', { n: formatNumber(count) })
  const kinds = count > 0 ? kindsText(t, selection.items.values()) : t('Choose photos and videos')
  const leave = (
    <Button
      variant="ghost"
      size={desktop ? 'icon' : 'touch'}
      aria-label={t('Leave selection')}
      onClick={selection.exit}
    >
      <CloseIcon />
    </Button>
  )
  const deselect =
    count > 0 ? (
      <Button variant="ghost" className={cn(!desktop && 'h-11 px-2.5')} onClick={selection.clear}>
        {t('Deselect all')}
      </Button>
    ) : null

  if (desktop) {
    return (
      // As tall as the top bar it replaces, so nothing below moves.
      <header className="sticky top-0 z-30 flex min-h-[69px] flex-wrap items-center gap-x-3 gap-y-2 border-b border-border bg-card py-3 pr-8 pl-5">
        {leave}
        <p className="text-md tabular-nums" aria-live="polite">
          {title}
        </p>
        <span className="text-sm text-muted-foreground tabular-nums">{kinds}</span>
        <div className="ml-auto flex flex-wrap items-center gap-2">
          {deselect}
          {actions}
        </div>
      </header>
    )
  }
  return (
    <>
      {/* Over the page, so the photos stay where the long press left them. */}
      <header className="fixed inset-x-0 top-0 z-30 flex items-center gap-1 border-b border-border bg-card py-1 pr-2 pl-1 pt-[max(4px,env(safe-area-inset-top))]">
        {leave}
        <div className="flex min-w-0 flex-1 flex-col">
          <p className="text-md tabular-nums" aria-live="polite">
            {title}
          </p>
          <span className="truncate text-cap text-muted-foreground tabular-nums">{kinds}</span>
        </div>
        {deselect}
      </header>
      {actions ? (
        <div className="fixed inset-x-0 bottom-[calc(78px+env(safe-area-inset-bottom))] z-30 flex flex-col gap-2 border-t border-border bg-card px-3 pt-2.5 pb-2.5">
          {actions}
        </div>
      ) : null}
    </>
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
  const [failure, setFailure] = useState<string | null>(null)
  const reasonId = useId()
  const items = [...selection.items.values()]
  const count = items.length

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
  const download = (
    <Button
      variant="primary"
      className={cn(!desktop && 'h-11 flex-1')}
      disabled={count === 0 || downloadReason !== null || downloading}
      aria-describedby={downloadReason ? reasonId : undefined}
      onClick={() => {
        setFailure(null)
        setDownloading(true)
        downloadArchive(items.map((item) => item.id))
          .catch((error: unknown) => setFailure(errorMessage(t, error)))
          .finally(() => setDownloading(false))
      }}
    >
      <DownloadIcon />
      {downloading ? t('Preparing the download…') : t('Download')}
    </Button>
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
