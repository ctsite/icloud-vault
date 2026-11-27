/**
 * An item's details: where it is, its times, the iCloud account, where it
 * is stored (a plain fact: "In the vault and iCloud" or "Only in the
 * vault", never a warning), the checksum, the earlier contents kept after a
 * change in iCloud, and its place in the backup folder. A side panel beside
 * the list on desktops, a bottom sheet on phones, and the preview's panel.
 */
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { FileGlyph } from './file-glyph'
import { isWaiting } from './kinds'
import { canPreview, pathText, useItemLine } from './text'

import { saveFrom } from '@/api/downloads'
import { errorMessage } from '@/api/errors'
import type { AccountSummary, FileDetail, FileItem } from '@/api/types'
import { paths } from '@/app/paths'
import { DownloadIcon, MoreIcon, TrashIcon } from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Skeleton } from '@/components/ui/states'
import { Pill } from '@/components/ui/status'
import { formatBytes, formatDate, formatDateTime } from '@/lib/format'
import { cn } from '@/lib/utils'

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </>
  )
}

/** The facts of an item (the rows). */
export function FileFacts({
  detail,
  account,
}: {
  detail: FileDetail
  account: AccountSummary | undefined
}) {
  const { t, i18n } = useTranslation()
  return (
    <dl className="grid grid-cols-[minmax(84px,auto)_1fr] gap-x-4 gap-y-2.5 text-sm">
      <Row label={t('Location')}>{pathText(detail.path)}</Row>
      {detail.modifiedAt ? (
        <Row label={t('Modified')}>{formatDateTime(detail.modifiedAt, i18n.language)}</Row>
      ) : null}
      {detail.createdAt ? (
        <Row label={t('Created')}>{formatDateTime(detail.createdAt, i18n.language)}</Row>
      ) : null}
      <Row label={t('iCloud account')}>
        <span className="flex items-center gap-2">
          <PersonAvatar size="sm" person={account?.owner ?? null} />
          <span className="min-w-0">{account?.name ?? detail.account.name}</span>
        </span>
      </Row>
      <Row label={t('Stored')}>
        <span data-testid="file-stored">
          {detail.inIcloud ? t('In the vault and iCloud') : t('Only in the vault')}
        </span>
        {detail.icloudState === 'recently_deleted' && detail.icloudExpiresAt ? (
          <span className="block text-cap text-muted-foreground">
            {t("In iCloud's Recently Deleted until {date}", {
              date: formatDate(detail.icloudExpiresAt, i18n.language),
            })}
          </span>
        ) : null}
      </Row>
      {detail.kind === 'file' ? (
        <Row label={t('Checksum')}>
          {detail.checksum === 'matched' ? (
            <Pill tone="ok">{t('Verified')}</Pill>
          ) : detail.checksum === 'unchecked' ? (
            <Pill tone="off">{t('Not checked against iCloud')}</Pill>
          ) : isWaiting(detail) ? (
            t('Waiting to download')
          ) : (
            '—'
          )}
        </Row>
      ) : null}
    </dl>
  )
}

/** The earlier contents kept after changes in iCloud, and where the item is on the NAS. */
export function FileExtras({ detail }: { detail: FileDetail }) {
  const { t, i18n } = useTranslation()
  return (
    <>
      {detail.versions.length > 0 ? (
        <section aria-labelledby={`versions-${detail.id}`} className="flex flex-col gap-2">
          <h3 id={`versions-${detail.id}`} className="text-sm">
            {t('Earlier versions')}
          </h3>
          <p className="text-cap text-muted-foreground">
            {t('When a file changes in iCloud, the vault keeps the content before for 30 days.')}
          </p>
          <ul className="flex flex-col gap-1.5">
            {detail.versions.map((version) => (
              <li key={version.id} className="flex items-center gap-2 text-sm">
                <span className="min-w-0 flex-1">
                  <span className="block tabular-nums">
                    {t('Replaced {when}', {
                      when: formatDateTime(version.replacedAt, i18n.language),
                    })}
                  </span>
                  <span className="block text-cap text-muted-foreground tabular-nums">
                    {t('{size}, kept until {date}', {
                      size: formatBytes(version.size),
                      date: formatDate(version.purgeAt, i18n.language),
                    })}
                  </span>
                </span>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={t('Download this version')}
                  onClick={() => saveFrom(version.url)}
                >
                  <DownloadIcon size={16} />
                </Button>
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      {detail.backupPath ? (
        <p className="text-cap text-muted-foreground">
          {t('Location in the backup folder:')}{' '}
          <span className="mono break-all text-foreground">{detail.backupPath}</span>
        </p>
      ) : null}
    </>
  )
}

/** The panel beside the list (desktops): the chosen item, or the folder itself. */
export function InfoPanel({
  item,
  detail,
  account,
  folderId,
  onRemove,
  onZip,
  className,
}: {
  item: FileItem
  /** The item's details; undefined while they load (or for a drive's top level). */
  detail: FileDetail | undefined
  account: AccountSummary | undefined
  /** The folder the list shows, whose files the preview steps through. */
  folderId: string
  onRemove?: () => void
  onZip?: () => void
  className?: string
}) {
  const { t } = useTranslation()
  const line = useItemLine()
  const waiting = isWaiting(item)
  return (
    <aside
      aria-label={t('Info')}
      className={cn(
        'flex flex-col gap-4 self-start rounded-[22px] border border-border bg-card p-5',
        className,
      )}
    >
      <div className="grid aspect-[4/3] place-items-center overflow-hidden rounded-xl border border-border bg-muted/50">
        {item.thumb ? (
          <img src={item.thumb.url} alt="" className="size-full object-contain" />
        ) : (
          <FileGlyph item={item} size="huge" />
        )}
      </div>
      <div className="flex flex-col gap-0.5">
        <h2 className="text-base break-words">{item.name}</h2>
        <p className="text-sm text-muted-foreground tabular-nums">{line(item)}</p>
      </div>
      {item.kind === 'file' ? (
        <div className="flex items-center gap-2">
          {canPreview(item) ? (
            <Button variant="primary" className="flex-1" asChild>
              <Link to={paths.file(item.id, folderId)}>{t('Preview')}</Link>
            </Button>
          ) : null}
          <Button
            className="flex-1"
            disabled={waiting || !detail?.contentUrl}
            onClick={() => detail?.contentUrl && saveFrom(detail.contentUrl)}
          >
            <DownloadIcon size={16} />
            {t('Download')}
          </Button>
          {onRemove && detail?.canRemove ? <ItemMore onRemove={onRemove} /> : null}
        </div>
      ) : item.id !== folderId ? (
        <div className="flex items-center gap-2">
          <Button variant="primary" className="flex-1" asChild>
            <Link to={paths.folder(item.id)}>{t('Open')}</Link>
          </Button>
          {onZip ? (
            <Button className="flex-1" onClick={onZip}>
              <DownloadIcon size={16} />
              {t('ZIP', { context: 'download' })}
            </Button>
          ) : null}
          {onRemove && detail?.canRemove ? <ItemMore onRemove={onRemove} /> : null}
        </div>
      ) : null}
      {detail ? (
        <>
          <FileFacts detail={detail} account={account} />
          <hr className="border-0 border-t border-border" />
          <FileExtras detail={detail} />
        </>
      ) : item.id === folderId ? (
        <FolderFacts item={item} account={account} />
      ) : (
        <div className="flex flex-col gap-2" aria-hidden="true">
          <Skeleton className="h-4 w-3/4" />
          <Skeleton className="h-4 w-1/2" />
          <Skeleton className="h-4 w-2/3" />
        </div>
      )}
    </aside>
  )
}

/** A drive's top level: no details of its own, the account it is. */
function FolderFacts({ item, account }: { item: FileItem; account: AccountSummary | undefined }) {
  const { t, i18n } = useTranslation()
  return (
    <dl className="grid grid-cols-[minmax(84px,auto)_1fr] gap-x-4 gap-y-2.5 text-sm">
      <Row label={t('iCloud account')}>
        <span className="flex items-center gap-2">
          <PersonAvatar size="sm" person={account?.owner ?? null} />
          <span className="min-w-0">{account?.name ?? item.name}</span>
        </span>
      </Row>
      {item.modifiedAt ? (
        <Row label={t('Last synced')}>{formatDateTime(item.modifiedAt, i18n.language)}</Row>
      ) : null}
    </dl>
  )
}

function ItemMore({ onRemove }: { onRemove: () => void }) {
  const { t } = useTranslation()
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button size="icon" aria-label={t('More actions')}>
          <MoreIcon size={18} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuItem onSelect={onRemove}>
          <TrashIcon />
          {t('Remove from the vault')}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** A short failure line for a panel whose details did not load. */
export function DetailError({ error }: { error: unknown }) {
  const { t } = useTranslation()
  return <p className="text-sm text-st-err">{errorMessage(t, error)}</p>
}
