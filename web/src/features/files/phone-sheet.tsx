/**
 * Phones: a file's sheet, opened by tapping it in a list. Preview first,
 * Download beside it, then where it is, when it changed, its iCloud account
 * and where it is stored, and "Remove from the vault" for those who may.
 */
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { FileGlyph } from './file-glyph'
import { isWaiting } from './kinds'
import { canPreview, pathText, useItemLine } from './text'

import { saveFrom } from '@/api/downloads'
import type { AccountSummary, FileDetail, FileItem } from '@/api/types'
import { paths } from '@/app/paths'
import { DownloadIcon, TrashIcon } from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import { Skeleton } from '@/components/ui/states'
import { formatDateTime } from '@/lib/format'

export function FilePhoneSheet({
  open,
  onOpenChange,
  item,
  detail,
  account,
  folderId,
  onRemove,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  item: FileItem
  detail: FileDetail | undefined
  account: AccountSummary | undefined
  folderId: string
  onRemove?: () => void
}) {
  const { t, i18n } = useTranslation()
  const line = useItemLine()
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent className="gap-4 px-4 pt-2">
        <div className="flex items-center gap-3 pt-2">
          <FileGlyph item={item} size="large" />
          <div className="flex min-w-0 flex-col">
            <SheetTitle className="text-lg break-words">{item.name}</SheetTitle>
            <SheetDescription className="text-sm text-muted-foreground tabular-nums">
              {line(item)}
            </SheetDescription>
          </div>
        </div>
        <div className="flex gap-2.5 [&>*]:h-12 [&>*]:flex-1">
          {canPreview(item) ? (
            <Button variant="primary" asChild>
              <Link to={paths.file(item.id, folderId)}>{t('Preview')}</Link>
            </Button>
          ) : null}
          <Button
            disabled={isWaiting(item) || !detail?.contentUrl}
            onClick={() => detail?.contentUrl && saveFrom(detail.contentUrl)}
          >
            <DownloadIcon size={18} />
            {t('Download')}
          </Button>
        </div>
        {detail ? (
          <dl className="grid grid-cols-[88px_1fr] gap-x-3 gap-y-3 text-[15px]">
            <dt className="text-muted-foreground">{t('Location')}</dt>
            <dd className="min-w-0 break-words">{pathText(detail.path.slice(1))}</dd>
            {detail.modifiedAt ? (
              <>
                <dt className="text-muted-foreground">{t('Modified')}</dt>
                <dd className="tabular-nums">{formatDateTime(detail.modifiedAt, i18n.language)}</dd>
              </>
            ) : null}
            <dt className="text-muted-foreground">{t('Account', { context: 'icloud' })}</dt>
            <dd className="flex items-center gap-2">
              <PersonAvatar size="sm" person={account?.owner ?? null} />
              {account?.name ?? detail.account.name}
            </dd>
            <dt className="text-muted-foreground">{t('Stored')}</dt>
            <dd data-testid="file-stored">
              {detail.inIcloud ? t('In the vault and iCloud') : t('Only in the vault')}
            </dd>
          </dl>
        ) : (
          <div className="flex flex-col gap-2" aria-hidden="true">
            <Skeleton className="h-4 w-3/4" />
            <Skeleton className="h-4 w-1/2" />
          </div>
        )}
        {onRemove && detail?.canRemove ? (
          <Button variant="ghost" className="h-12" onClick={onRemove}>
            <TrashIcon size={18} />
            {t('Remove from the vault')}
          </Button>
        ) : null}
      </SheetContent>
    </Sheet>
  )
}
