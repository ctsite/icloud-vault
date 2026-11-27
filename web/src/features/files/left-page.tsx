/**
 * Recently deleted in iCloud (`/files/left-icloud`): files and folders that
 * left iCloud Drive in the last 30 days and are still in the vault, over
 * every drive the user sees, the most recent first. It is for tidying up
 * when there is time, not a to-do list: chosen rows can be removed from the
 * vault; whatever is left stays for good, in its folder like any other file.
 */
import { useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useSearchParams } from 'react-router'

import { FileGlyph } from './file-glyph'
import { DriveFilter, FilesListShell, RowMenu } from './list-parts'
import { RemoveFilesDialog } from './remove-dialog'
import { useFileSelection } from './selection'
import { itemHref, pathText } from './text'

import { errorMessage } from '@/api/errors'
import { useFileLocations, useFilesLeft } from '@/api/files'
import { useAccounts, useCurrentUser } from '@/api/queries'
import { canRemove } from '@/api/trash'
import type { FileLeftRow } from '@/api/types'
import { paths } from '@/app/paths'
import { FolderIcon, HistoryIcon, InfoCircleIcon, TrashIcon } from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { DropdownMenuItem } from '@/components/ui/dropdown-menu'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'
import { SelectionBarView } from '@/features/library/selection-bar'
import { formatBytes, formatDay, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

export function Component() {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items
  const accountMap = useMemo(() => new Map((accounts ?? []).map((a) => [a.id, a])), [accounts])
  const drives = useFileLocations().data?.drives ?? []
  const [params, setParams] = useSearchParams()
  const accountId = params.get('account')
  const filter = useMemo(() => (accountId ? [accountId] : []), [accountId])
  const left = useFilesLeft(filter)
  const rows = useMemo(() => left.data?.pages.flatMap((p) => p.items) ?? [], [left.data])
  const selection = useFileSelection<FileLeftRow>()
  const [removing, setRemoving] = useState<FileLeftRow[] | null>(null)
  const { exit } = selection
  useEffect(() => exit(), [accountId, exit])
  const mayRemove = (row: FileLeftRow) =>
    canRemove(accountMap.get(row.accountId)?.access, user.role)
  const chosen = [...selection.items.values()]

  const toggle = (row: FileLeftRow) =>
    selection.update((state) => {
      const items = new Map(state.items)
      if (items.has(row.id)) items.delete(row.id)
      else items.set(row.id, row)
      return { items, anchor: null, active: true }
    })

  const size = (row: FileLeftRow) =>
    row.kind === 'folder'
      ? t('{n} items', {
          count: row.nested,
          n: formatNumber(row.nested),
          defaultValue_one: '{n} item',
        })
      : formatBytes(row.size ?? 0)
  const where = (row: FileLeftRow) => pathText(row.path.slice(1)) || '—'
  const folderOf = (row: FileLeftRow) => row.path.at(-1)?.id ?? ''

  let list
  if (left.isError) {
    list = (
      <ErrorState
        as="h2"
        title={t("Couldn't load the list")}
        action={
          <Button size="sm" onClick={() => void left.refetch()}>
            {t('Try again')}
          </Button>
        }
      >
        {errorMessage(t, left.error)}
      </ErrorState>
    )
  } else if (!left.data) {
    list = <Skeleton className="h-64 w-full rounded-xl" />
  } else if (rows.length === 0) {
    list = (
      <EmptyState
        as="h2"
        icon={<HistoryIcon />}
        title={t('Nothing left iCloud lately')}
        className="py-12"
      >
        {t(
          'Files deleted in iCloud Drive in the last 30 days and still in the vault are listed here.',
        )}
      </EmptyState>
    )
  } else if (desktop) {
    list = (
      <table
        aria-label={t('Recently deleted in iCloud')}
        className="w-full border-collapse text-[14px] leading-5"
      >
        <thead>
          <tr className="text-left text-[13px] text-muted-foreground">
            <th scope="col" className="w-10 border-b border-border py-2 pl-3">
              <span className="sr-only">{t('Chosen')}</span>
            </th>
            <th scope="col" className="border-b border-border py-2 font-semibold">
              {t('Name')}
            </th>
            <th scope="col" className="w-[26%] border-b border-border py-2 font-semibold">
              {t('Original location')}
            </th>
            <th
              scope="col"
              className="w-[110px] border-b border-border py-2 pr-4 text-right font-semibold"
            >
              {t('Size', { context: 'bytes' })}
            </th>
            <th scope="col" className="w-[150px] border-b border-border py-2 font-semibold">
              {t('Deleted in iCloud')}
            </th>
            <th scope="col" className="w-12 border-b border-border py-2">
              <span className="sr-only">{t('Actions')}</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => {
            const isChosen = selection.has(row.id)
            const account = accountMap.get(row.accountId)
            return (
              <tr
                key={row.id}
                data-testid="file-row"
                className={cn(
                  '[&>td]:py-1.5',
                  isChosen &&
                    '[&>td]:bg-primary-soft/60 [&>td:first-child]:rounded-l-xl [&>td:last-child]:rounded-r-xl',
                )}
              >
                <td className="pl-3">
                  <Checkbox
                    aria-label={t('Choose {name}', { name: row.name })}
                    checked={isChosen}
                    disabled={!mayRemove(row)}
                    onChange={() => toggle(row)}
                  />
                </td>
                <td>
                  <span className="flex items-center gap-3">
                    <FileGlyph item={row} />
                    <Link
                      to={itemHref(row, folderOf(row))}
                      className="min-w-0 break-words hover:underline"
                    >
                      {row.name}
                    </Link>
                  </span>
                </td>
                <td className="text-muted-foreground">
                  <span className="flex min-w-0 items-center gap-2">
                    <PersonAvatar size="sm" person={account?.owner ?? null} />
                    <span className="min-w-0 break-words">{where(row)}</span>
                  </span>
                </td>
                <td className="pr-4 text-right text-muted-foreground tabular-nums">{size(row)}</td>
                <td className="text-muted-foreground tabular-nums">
                  {formatDay(row.leftIcloudAt, i18n.language)}
                </td>
                <td className="pr-2 text-right">
                  <RowMenu name={row.name}>
                    <DropdownMenuItem asChild>
                      <Link
                        to={
                          row.path.length > 1
                            ? paths.folder(folderOf(row))
                            : paths.drive(row.accountId)
                        }
                      >
                        <FolderIcon />
                        {t('Show in its folder')}
                      </Link>
                    </DropdownMenuItem>
                    {mayRemove(row) ? (
                      <DropdownMenuItem onSelect={() => setRemoving([row])}>
                        <TrashIcon />
                        {t('Remove from the vault')}
                      </DropdownMenuItem>
                    ) : null}
                  </RowMenu>
                </td>
              </tr>
            )
          })}
        </tbody>
      </table>
    )
  } else {
    list = (
      <ul
        aria-label={t('Recently deleted in iCloud')}
        className="m-0 flex list-none flex-col gap-1 p-0"
      >
        {rows.map((row) => (
          <li key={row.id} data-testid="file-row">
            <label
              htmlFor={`pick-${row.id}`}
              className={cn(
                'flex min-h-[64px] items-center gap-3 rounded-2xl px-1 py-2',
                selection.has(row.id) && 'bg-primary-soft/60',
              )}
            >
              <Checkbox
                id={`pick-${row.id}`}
                className="ml-2 shrink-0"
                checked={selection.has(row.id)}
                disabled={!mayRemove(row)}
                onChange={() => toggle(row)}
              />
              <FileGlyph item={row} size="large" />
              <span className="flex min-w-0 flex-1 flex-col leading-snug">
                <span className="text-[16px] break-words">{row.name}</span>
                <span className="text-[13px] text-muted-foreground tabular-nums">
                  {t('{where}, {date}', {
                    where: where(row),
                    date: formatDay(row.leftIcloudAt, i18n.language),
                  })}
                </span>
              </span>
            </label>
          </li>
        ))}
      </ul>
    )
  }

  return (
    <FilesListShell
      place={{ kind: 'left' }}
      title={t('Recently deleted in iCloud')}
      description={t(
        "These files are still in the vault. Remove the ones you don't want to keep too; whatever you leave stays for good.",
      )}
      tools={
        // Only with two drives or more; otherwise phones keep the avatar there.
        drives.filter((d) => d.state !== 'off').length > 1 ? (
          <DriveFilter
            drives={drives}
            value={accountId}
            onChange={(id) => setParams(id ? { account: id } : {}, { replace: true })}
          />
        ) : undefined
      }
      selecting={selection.active}
    >
      {list}
      {rows.length > 0 ? (
        <p className="flex items-start gap-2 text-cap text-muted-foreground">
          <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
          {t(
            'Only the last 30 days are listed; older ones stay in the vault, in their folders like any other file.',
          )}
        </p>
      ) : null}
      {selection.active ? (
        <SelectionBarView
          count={selection.count}
          detail={
            chosen.length === 0
              ? t('Choose files and folders')
              : t('Removed, they wait in the trash for 30 days first')
          }
          onExit={selection.exit}
          onClear={selection.clear}
          actions={
            <Button
              variant="on-glass"
              className="h-11 px-3"
              disabled={chosen.length === 0}
              onClick={() => setRemoving(chosen)}
            >
              <TrashIcon size={18} />
              {t('Remove from the vault')}
            </Button>
          }
        />
      ) : null}
      <RemoveFilesDialog
        items={removing ?? []}
        open={removing !== null}
        onOpenChange={(open) => {
          if (!open) setRemoving(null)
        }}
        onRemoved={(result) => {
          setRemoving(null)
          selection.exit()
          toast({
            title: t('Moved {n} items to the trash', {
              count: result.removed,
              n: formatNumber(result.removed),
              defaultValue_one: 'Moved {n} item to the trash',
            }),
          })
        }}
      />
    </FilesListShell>
  )
}
