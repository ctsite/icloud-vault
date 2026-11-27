/**
 * The files' trash (`/files/trash`): what was removed from the vault, over
 * every drive the user sees, the most recently removed first. Each row says
 * where it was, who removed it and when, and the days left before it is
 * deleted from the NAS (7 or fewer: a warning label). A folder removed whole
 * is one row and is restored whole, its folders made again when they are
 * gone. Chosen rows are restored or cleared now; the header empties the
 * trash. Only the vault is affected: iCloud Drive never changes.
 */
import { useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'

import { FileGlyph } from './file-glyph'
import { kindLabel } from './kinds'
import { useFileSelection, type FileSelection } from './selection'
import { pathText } from './text'
import { DriveFilter, FilesListShell, RowMenu } from './list-parts'

import { errorMessage } from '@/api/errors'
import {
  useEmptyFileTrash,
  useFileLocations,
  useFileTrash,
  usePurgeFiles,
  useRestoreFiles,
} from '@/api/files'
import { useAccounts, useCurrentUser } from '@/api/queries'
import { canRemove } from '@/api/trash'
import type { AccountSummary, FileTrashRow } from '@/api/types'
import { InfoCircleIcon, TrashIcon, UndoIcon } from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { ConfirmDialog } from '@/components/ui/dialog'
import { DropdownMenuItem } from '@/components/ui/dropdown-menu'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'
import { SelectionBarView } from '@/features/library/selection-bar'
import { daysLeft, daysLeftLabel } from '@/features/photos/trash/trash-text'
import { formatBytes, formatNumber, formatWhen } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

function useRowLine() {
  const { t } = useTranslation()
  return (row: FileTrashRow) =>
    row.kind === 'folder'
      ? t('Folder, {n} items inside, {size}', {
          n: formatNumber(row.nested),
          size: formatBytes(row.bytes),
        })
      : t('{kind}, {size}', { kind: kindLabel(t, row), size: formatBytes(row.bytes) })
}

function LeftLabel({ row, now }: { row: FileTrashRow; now: Date }) {
  const { t } = useTranslation()
  const days = daysLeft(Date.parse(row.purgeAt), now)
  return (
    <span
      className={cn(
        'whitespace-nowrap tabular-nums',
        days <= 7 &&
          'rounded-full bg-st-warn-bg px-2 py-0.5 text-[12.5px] font-semibold text-st-warn',
      )}
    >
      {daysLeftLabel(t, days)}
    </span>
  )
}

function RemovedBy({ row }: { row: FileTrashRow }) {
  const { t, i18n } = useTranslation()
  const when = formatWhen(row.trashedAt, i18n.language)
  return (
    <>
      {row.trashedBy
        ? t('{name}, {when}', { name: row.trashedBy.displayName, when })
        : t('Mirror mode, {when}', { when })}
    </>
  )
}

function Where({ row, accounts }: { row: FileTrashRow; accounts: Map<string, AccountSummary> }) {
  const account = accounts.get(row.accountId)
  return (
    <span className="flex min-w-0 items-center gap-2">
      <PersonAvatar size="sm" person={account?.owner ?? null} />
      <span className="min-w-0 break-words">{pathText(row.originalPath.slice(1)) || '—'}</span>
    </span>
  )
}

export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items
  const accountMap = useMemo(() => new Map((accounts ?? []).map((a) => [a.id, a])), [accounts])
  const drives = useFileLocations().data?.drives ?? []
  const [params, setParams] = useSearchParams()
  const accountId = params.get('account')
  const filter = useMemo(() => (accountId ? [accountId] : []), [accountId])
  const trash = useFileTrash(filter)
  const rows = useMemo(() => trash.data?.pages.flatMap((p) => p.items) ?? [], [trash.data])
  const total = trash.data?.pages[0]?.total ?? 0
  const trashDays = trash.data?.pages[0]?.trashDays ?? 30
  const selection = useFileSelection<FileTrashRow>()
  const restore = useRestoreFiles()
  const purge = usePurgeFiles()
  const empty = useEmptyFileTrash()
  const [clearing, setClearing] = useState<FileTrashRow[] | null>(null)
  const [emptying, setEmptying] = useState(false)
  const now = new Date()
  const line = useRowLine()
  const mayChange = (row: FileTrashRow) =>
    canRemove(accountMap.get(row.accountId)?.access, user.role)
  const clearable = rows.filter(mayChange)
  const { exit } = selection
  useEffect(() => exit(), [accountId, exit])

  const chosen = [...selection.items.values()]
  const allowed = chosen.length > 0 && chosen.every(mayChange)

  const restoreRows = (list: FileTrashRow[]) =>
    restore.mutate(
      list.map((row) => row.id),
      {
        onSuccess: (result) => {
          selection.exit()
          toast({
            title: t('Restored {n} items', {
              count: result.restored,
              n: formatNumber(result.restored),
              defaultValue_one: 'Restored {n} item',
            }),
          })
        },
      },
    )

  const menu = (row: FileTrashRow) =>
    mayChange(row) ? (
      <RowMenu name={row.name}>
        <DropdownMenuItem onSelect={() => restoreRows([row])}>
          <UndoIcon />
          {t('Restore')}
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={() => setClearing([row])}>
          <TrashIcon />
          {t('Clear now')}
        </DropdownMenuItem>
      </RowMenu>
    ) : null

  const toggle = (row: FileTrashRow) =>
    selection.update((state) => {
      const items = new Map(state.items)
      if (items.has(row.id)) items.delete(row.id)
      else items.set(row.id, row)
      return { items, anchor: null, active: true }
    })

  let list
  if (trash.isError) {
    list = (
      <ErrorState
        as="h2"
        title={t("Couldn't load the trash")}
        action={
          <Button size="sm" onClick={() => void trash.refetch()}>
            {t('Try again')}
          </Button>
        }
      >
        {errorMessage(t, trash.error)}
      </ErrorState>
    )
  } else if (!trash.data) {
    list = <Skeleton className="h-64 w-full rounded-xl" />
  } else if (rows.length === 0) {
    list = (
      <EmptyState as="h2" icon={<TrashIcon />} title={t('The trash is empty')} className="py-12">
        {t(
          'Files and folders removed from the vault wait here for {days} days first; you can restore them all that time.',
          { days: formatNumber(trashDays) },
        )}
      </EmptyState>
    )
  } else if (desktop) {
    list = (
      <TrashTable
        rows={rows}
        selection={selection}
        toggle={toggle}
        line={line}
        accounts={accountMap}
        now={now}
        menu={menu}
      />
    )
  } else {
    list = (
      <ul aria-label={t('Trash')} className="m-0 flex list-none flex-col gap-1 p-0">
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
                onChange={() => toggle(row)}
              />
              <FileGlyph item={row} size="large" />
              <span className="flex min-w-0 flex-1 flex-col leading-snug">
                <span className="text-[16px] break-words">{row.name}</span>
                <span className="text-[13px] text-muted-foreground">
                  {pathText(row.originalPath.slice(1))} · <RemovedBy row={row} />
                </span>
              </span>
              <LeftLabel row={row} now={now} />
            </label>
          </li>
        ))}
      </ul>
    )
  }

  return (
    <FilesListShell
      place={{ kind: 'trash' }}
      title={t('Trash')}
      description={t(
        'Files removed from the vault stay here for {days} days, then are deleted from the NAS. Only the vault is affected; files in iCloud Drive don’t change. Every drive you see is in this one list.',
        { days: formatNumber(trashDays) },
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
      actions={
        rows.length > 0 ? (
          <Button
            variant="danger-ghost"
            className="border-st-err-dot"
            disabled={clearable.length === 0}
            onClick={() => {
              empty.reset()
              setEmptying(true)
            }}
          >
            {t('Empty the trash')}
          </Button>
        ) : null
      }
      selecting={selection.active}
    >
      {list}
      {rows.length > 0 ? (
        <p className="flex items-start gap-2 text-cap text-muted-foreground">
          <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
          {t(
            'Restoring puts items back where they were; a folder that is no longer there is made again. A folder removed whole is one row, and is restored whole.',
          )}
        </p>
      ) : null}
      {selection.active ? (
        <SelectionBarView
          count={selection.count}
          detail={
            chosen.length === 0
              ? t('Choose files and folders')
              : t('{n} items, {size} in all', {
                  count: chosen.length,
                  n: formatNumber(chosen.length),
                  size: formatBytes(chosen.reduce((s, r) => s + r.bytes, 0)),
                  defaultValue_one: '{n} item, {size} in all',
                })
          }
          onExit={selection.exit}
          onClear={selection.clear}
          actions={
            <>
              <Button
                variant="on-glass"
                className="h-11 px-3"
                disabled={!allowed || purge.isPending}
                onClick={() => setClearing(chosen)}
              >
                <TrashIcon size={18} />
                {t('Clear now')}
              </Button>
              <Button
                variant="primary"
                className="h-11"
                disabled={!allowed || restore.isPending}
                onClick={() => restoreRows(chosen)}
              >
                <UndoIcon size={18} />
                {t('Restore')}
              </Button>
            </>
          }
        />
      ) : null}
      {restore.isError ? (
        <p role="alert" className="text-sm text-st-err">
          {errorMessage(t, restore.error)}
        </p>
      ) : null}
      <ConfirmDialog
        open={clearing !== null}
        onOpenChange={(open) => {
          if (!open) setClearing(null)
        }}
        title={t('Clear {n} items now?', {
          count: clearing?.length ?? 0,
          n: formatNumber(clearing?.length ?? 0),
          defaultValue_one: 'Clear {n} item now?',
        })}
        description={t(
          "They are deleted from the NAS, with what the folders hold, and can't be restored. Files in iCloud Drive aren't affected.",
        )}
        confirmLabel={t('Clear now')}
        pending={purge.isPending}
        onConfirm={() =>
          purge.mutate(
            (clearing ?? []).map((row) => row.id),
            {
              onSuccess: (result) => {
                setClearing(null)
                selection.exit()
                toast({
                  title: t('Cleared {n} items', {
                    count: result.purged,
                    n: formatNumber(result.purged),
                    defaultValue_one: 'Cleared {n} item',
                  }),
                })
              },
            },
          )
        }
      >
        {purge.isError ? (
          <p role="alert" className="text-sm text-st-err">
            {errorMessage(t, purge.error)}
          </p>
        ) : null}
      </ConfirmDialog>
      <ConfirmDialog
        open={emptying}
        onOpenChange={setEmptying}
        title={t('Empty the trash?')}
        description={t(
          "The {n} items in the trash are deleted from the NAS and can't be restored. Files in iCloud Drive aren't affected.",
          {
            count: clearable.length,
            n: formatNumber(clearable.length),
            defaultValue_one:
              "The {n} item in the trash is deleted from the NAS and can't be restored. Files in iCloud Drive aren't affected.",
          },
        )}
        confirmLabel={t('Empty the trash')}
        pending={empty.isPending}
        onConfirm={() =>
          empty.mutate(accountId ? [accountId] : undefined, {
            onSuccess: (result) => {
              setEmptying(false)
              selection.exit()
              toast({
                title: t('Cleared {n} items', {
                  count: result.purged,
                  n: formatNumber(result.purged),
                  defaultValue_one: 'Cleared {n} item',
                }),
              })
            },
          })
        }
      >
        {clearable.length < total || empty.isError ? (
          <div className="flex flex-col gap-2">
            {clearable.length < total ? (
              <p className="text-sm">
                {t(
                  '{n} more items belong to iCloud accounts you only view; they stay in the trash for their owner to decide.',
                  {
                    count: total - clearable.length,
                    n: formatNumber(total - clearable.length),
                    defaultValue_one:
                      '{n} more item belongs to an iCloud account you only view; it stays in the trash for its owner to decide.',
                  },
                )}
              </p>
            ) : null}
            {empty.isError ? (
              <p role="alert" className="text-sm text-st-err">
                {errorMessage(t, empty.error)}
              </p>
            ) : null}
          </div>
        ) : null}
      </ConfirmDialog>
    </FilesListShell>
  )
}

function TrashTable({
  rows,
  selection,
  toggle,
  line,
  accounts,
  now,
  menu,
}: {
  rows: readonly FileTrashRow[]
  selection: FileSelection<FileTrashRow>
  toggle: (row: FileTrashRow) => void
  line: (row: FileTrashRow) => string
  accounts: Map<string, AccountSummary>
  now: Date
  menu: (row: FileTrashRow) => React.ReactNode
}) {
  const { t } = useTranslation()
  return (
    <table aria-label={t('Trash')} className="w-full border-collapse text-[14px] leading-5">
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
          <th scope="col" className="w-[18%] border-b border-border py-2 font-semibold">
            {t('Removed', { context: 'by' })}
          </th>
          <th scope="col" className="w-[120px] border-b border-border py-2 font-semibold">
            {t('Left', { context: 'days' })}
          </th>
          <th scope="col" className="w-12 border-b border-border py-2">
            <span className="sr-only">{t('Actions')}</span>
          </th>
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => {
          const chosen = selection.has(row.id)
          return (
            <tr
              key={row.id}
              data-testid="file-row"
              className={cn(
                '[&>td]:py-2',
                chosen &&
                  '[&>td]:bg-primary-soft/60 [&>td:first-child]:rounded-l-xl [&>td:last-child]:rounded-r-xl',
              )}
            >
              <td className="pl-3">
                <Checkbox
                  aria-label={t('Choose {name}', { name: row.name })}
                  checked={chosen}
                  onChange={() => toggle(row)}
                />
              </td>
              <td>
                <span className="flex items-center gap-3">
                  <FileGlyph item={row} />
                  <span className="flex min-w-0 flex-col leading-tight">
                    <span className="break-words">{row.name}</span>
                    <span className="text-cap text-muted-foreground tabular-nums">{line(row)}</span>
                  </span>
                </span>
              </td>
              <td className="text-muted-foreground">
                <Where row={row} accounts={accounts} />
              </td>
              <td className="text-muted-foreground tabular-nums">
                <RemovedBy row={row} />
              </td>
              <td>
                <LeftLabel row={row} now={now} />
              </td>
              <td className="pr-2 text-right">{menu(row)}</td>
            </tr>
          )
        })}
      </tbody>
    </table>
  )
}
