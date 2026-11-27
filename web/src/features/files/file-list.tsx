/**
 * A folder's items: a table (name, modified, size, kind) or a grid of tiles
 * on desktops, a list of rows on phones. Folders open in place, files open
 * their preview. Clicking a row (not its name) makes it the info panel's
 * item; while choosing, rows are chosen instead (shift for a range). Each
 * row has a menu of its actions. Files not downloaded yet dim their icon
 * and cannot be opened.
 */
import type { MouseEvent, ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { FileGlyph } from './file-glyph'
import { isWaiting, kindLabel } from './kinds'
import { choose, type FileSelection } from './selection'
import { canPreview, itemHref } from './text'

import type { FileItem } from '@/api/types'
import { paths } from '@/app/paths'
import {
  ChevronRightIcon,
  DownloadIcon,
  InfoCircleIcon,
  MoreIcon,
  PlayIcon,
  TrashIcon,
} from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { formatBytes, formatDay, formatDateTime, formatNumber } from '@/lib/format'
import { useMediaQuery } from '@/lib/hooks'
import { cn } from '@/lib/utils'

export interface FileListActions {
  /** The folder whose files a preview steps through. */
  folderId: string
  /** The drive's top level (its Desktop folder gets a computer). */
  top: boolean
  onInfo: (item: FileItem) => void
  onDownload: (item: FileItem) => void
  onZip: (item: FileItem) => void
  /** Undefined when the user may not remove these items. */
  onRemove?: (item: FileItem) => void
}

function ModifiedText({ item }: { item: FileItem }) {
  const { t, i18n } = useTranslation()
  if (isWaiting(item)) return <>{t('Waiting to download')}</>
  if (!item.modifiedAt) return <>—</>
  return (
    <>
      {item.kind === 'folder'
        ? formatDay(item.modifiedAt, i18n.language)
        : formatDateTime(item.modifiedAt, i18n.language)}
    </>
  )
}

function SizeText({ item }: { item: FileItem }) {
  const { t } = useTranslation()
  if (item.kind === 'folder') {
    if (isWaiting(item) || item.itemCount === null) return <>—</>
    return (
      <>
        {t('{n} items', {
          count: item.itemCount,
          n: formatNumber(item.itemCount),
          defaultValue_one: '{n} item',
        })}
      </>
    )
  }
  return <>{formatBytes(item.size ?? 0)}</>
}

/** The row's menu: open, download, info, remove. */
function ItemMenu({
  item,
  actions,
  trigger,
}: {
  item: FileItem
  actions: FileListActions
  trigger?: ReactNode
}) {
  const { t } = useTranslation()
  const waiting = isWaiting(item)
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        {trigger ?? (
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t('Actions for {name}', { name: item.name })}
          >
            <MoreIcon size={18} />
          </Button>
        )}
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {item.kind === 'folder' ? (
          <>
            <DropdownMenuItem asChild>
              <Link to={paths.folder(item.id)}>
                <ChevronRightIcon />
                {t('Open')}
              </Link>
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => actions.onZip(item)}>
              <DownloadIcon />
              {t('Download as a ZIP')}
            </DropdownMenuItem>
          </>
        ) : (
          <>
            {canPreview(item) ? (
              <DropdownMenuItem asChild>
                <Link to={paths.file(item.id, actions.folderId)}>
                  <PlayIcon />
                  {t('Preview')}
                </Link>
              </DropdownMenuItem>
            ) : null}
            <DropdownMenuItem disabled={waiting} onSelect={() => actions.onDownload(item)}>
              <DownloadIcon />
              {t('Download')}
            </DropdownMenuItem>
          </>
        )}
        <DropdownMenuItem onSelect={() => actions.onInfo(item)}>
          <InfoCircleIcon />
          {t('Info')}
        </DropdownMenuItem>
        {actions.onRemove ? (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => actions.onRemove?.(item)}>
              <TrashIcon />
              {t('Remove from the vault')}
            </DropdownMenuItem>
          </>
        ) : null}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** The item's name: a link that opens it, unless it is waiting to be downloaded. */
function NameLink({
  item,
  folderId,
  className,
}: {
  item: FileItem
  folderId: string
  className?: string
}) {
  const waiting = isWaiting(item) && item.kind === 'file'
  if (waiting) return <span className={cn('min-w-0 break-words', className)}>{item.name}</span>
  return (
    <Link
      to={itemHref(item, folderId)}
      className={cn('min-w-0 break-words hover:underline', className)}
      // The row's own click must not also run.
      onClick={(event) => event.stopPropagation()}
    >
      {item.name}
    </Link>
  )
}

interface ListProps {
  items: readonly FileItem[]
  selection: FileSelection<FileItem>
  current: string | null
  onCurrent: (item: FileItem) => void
  onOpen: (item: FileItem) => void
  actions: FileListActions
  label: string
}

/** Clicking a row: choose it while choosing, else show its info. */
function useRowClick({
  items,
  selection,
  onCurrent,
}: Pick<ListProps, 'items' | 'selection' | 'onCurrent'>) {
  return (event: MouseEvent, index: number) => {
    const item = items[index]
    if (!item) return
    if (selection.active) {
      selection.update((state) => choose(state, items, index, event.shiftKey))
    } else {
      onCurrent(item)
    }
  }
}

/** Desktops: the table. */
export function FileTable({
  items,
  selection,
  current,
  onCurrent,
  onOpen,
  actions,
  label,
}: ListProps) {
  const { t } = useTranslation()
  const narrow = useMediaQuery('(max-width: 1099.98px)')
  const click = useRowClick({ items, selection, onCurrent })
  return (
    <table aria-label={label} className="w-full border-collapse text-[14px] leading-5">
      <thead>
        <tr className="text-left text-[13px] text-muted-foreground">
          {selection.active ? (
            <th scope="col" className="w-10 border-b border-border py-2 pl-3">
              <span className="sr-only">{t('Chosen')}</span>
            </th>
          ) : null}
          <th scope="col" className="border-b border-border py-2 pl-3 font-semibold">
            {t('Name')}
          </th>
          <th scope="col" className="w-[190px] border-b border-border py-2 font-semibold">
            {t('Modified')}
          </th>
          <th
            scope="col"
            className="w-[110px] border-b border-border py-2 pr-4 text-right font-semibold"
          >
            {t('Size', { context: 'bytes' })}
          </th>
          {narrow ? null : (
            <th scope="col" className="w-[170px] border-b border-border py-2 font-semibold">
              {t('Kind')}
            </th>
          )}
          <th scope="col" className="w-12 border-b border-border py-2">
            <span className="sr-only">{t('Actions')}</span>
          </th>
        </tr>
      </thead>
      <tbody>
        {items.map((item, index) => {
          const chosen = selection.has(item.id)
          return (
            // Keyboard users open an item by its name and reach its info from its menu.
            <tr
              key={item.id}
              data-testid="file-row"
              aria-selected={selection.active ? chosen : undefined}
              onClick={(event) => click(event, index)}
              onDoubleClick={() => {
                if (!selection.active) onOpen(item)
              }}
              className={cn(
                'group cursor-default [&>td]:py-1.5',
                (chosen || (!selection.active && current === item.id)) &&
                  '[&>td]:bg-primary-soft/60 [&>td:first-child]:rounded-l-xl [&>td:last-child]:rounded-r-xl',
                'hover:[&>td]:bg-muted/60 hover:[&>td:first-child]:rounded-l-xl hover:[&>td:last-child]:rounded-r-xl',
              )}
            >
              {selection.active ? (
                <td className="pl-3">
                  <Checkbox
                    aria-label={t('Choose {name}', { name: item.name })}
                    checked={chosen}
                    onClick={(event) => event.stopPropagation()}
                    onChange={(event) => {
                      const range =
                        (event.nativeEvent as unknown as { shiftKey?: boolean }).shiftKey === true
                      selection.update((state) => choose(state, items, index, range))
                    }}
                  />
                </td>
              ) : null}
              <td className="py-1.5 pl-3">
                <span className="flex items-center gap-3">
                  <FileGlyph item={item} top={actions.top} />
                  <NameLink item={item} folderId={actions.folderId} />
                </span>
              </td>
              <td className="text-muted-foreground tabular-nums">
                <ModifiedText item={item} />
              </td>
              <td className="pr-4 text-right text-muted-foreground tabular-nums">
                <SizeText item={item} />
              </td>
              {narrow ? null : <td className="text-muted-foreground">{kindLabel(t, item)}</td>}
              <td className="pr-2 text-right">
                <ItemMenu item={item} actions={actions} />
              </td>
            </tr>
          )
        })}
      </tbody>
    </table>
  )
}

/** Desktops: the grid of tiles. */
export function FileGrid({
  items,
  selection,
  current,
  onCurrent,
  onOpen,
  actions,
  label,
}: ListProps) {
  const { t, i18n } = useTranslation()
  const click = useRowClick({ items, selection, onCurrent })
  return (
    <ul
      aria-label={label}
      className="m-0 grid list-none grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-x-4 gap-y-5 p-0"
    >
      {items.map((item, index) => {
        const chosen = selection.has(item.id)
        const highlighted = chosen || (!selection.active && current === item.id)
        return (
          // eslint-disable-next-line jsx-a11y-x/no-noninteractive-element-interactions, jsx-a11y-x/click-events-have-key-events
          <li
            key={item.id}
            data-testid="file-tile"
            onClick={(event) => click(event, index)}
            onDoubleClick={() => {
              if (!selection.active) onOpen(item)
            }}
            className="group relative flex min-w-0 flex-col gap-2"
          >
            <div
              className={cn(
                'relative grid aspect-[4/3] place-items-center overflow-hidden rounded-xl border border-border bg-card',
                highlighted && 'outline-2 outline-offset-2 outline-primary',
              )}
            >
              {item.thumb && !isWaiting(item) ? (
                <img
                  src={item.thumb.url}
                  alt=""
                  className="size-full object-cover"
                  loading="lazy"
                />
              ) : (
                <FileGlyph item={item} top={actions.top} size="large" />
              )}
              {selection.active ? (
                <span className="absolute top-2 left-2">
                  <Checkbox
                    aria-label={t('Choose {name}', { name: item.name })}
                    checked={chosen}
                    onClick={(event) => event.stopPropagation()}
                    onChange={() => selection.update((state) => choose(state, items, index, false))}
                  />
                </span>
              ) : (
                <span className="absolute top-1.5 right-1.5 opacity-0 group-focus-within:opacity-100 group-hover:opacity-100">
                  <ItemMenu
                    item={item}
                    actions={actions}
                    trigger={
                      <Button
                        variant="glass"
                        size="icon-sm"
                        aria-label={t('Actions for {name}', { name: item.name })}
                      >
                        <MoreIcon size={16} />
                      </Button>
                    }
                  />
                </span>
              )}
            </div>
            <div className="flex min-w-0 flex-col px-0.5 leading-tight">
              <NameLink item={item} folderId={actions.folderId} className="text-sm font-semibold" />
              <span className="text-cap text-muted-foreground tabular-nums">
                {item.kind === 'folder' ? (
                  <SizeText item={item} />
                ) : isWaiting(item) ? (
                  t('Waiting to download')
                ) : (
                  t('{size}, {date}', {
                    size: formatBytes(item.size ?? 0),
                    date: item.modifiedAt ? formatDay(item.modifiedAt, i18n.language) : '—',
                  })
                )}
              </span>
            </div>
          </li>
        )
      })}
    </ul>
  )
}

/**
 * Phones: one row per item. A folder opens; a file opens its info sheet
 * (with Preview first). While choosing, a tap chooses.
 */
export function FilePhoneList({
  items,
  selection,
  current,
  onCurrent,
  actions,
  label,
}: Omit<ListProps, 'onOpen'>) {
  const { t, i18n } = useTranslation()
  return (
    <ul aria-label={label} className="-mx-1 m-0 flex list-none flex-col gap-0.5 p-0">
      {items.map((item, index) => {
        const chosen = selection.has(item.id)
        const line =
          item.kind === 'folder' ? (
            <SizeText item={item} />
          ) : isWaiting(item) ? (
            t('Waiting to download')
          ) : (
            t('{date}, {size}', {
              date: item.modifiedAt ? formatDay(item.modifiedAt, i18n.language) : '—',
              size: formatBytes(item.size ?? 0),
            })
          )
        const body = (
          <>
            <FileGlyph item={item} top={actions.top} size="large" />
            <span className="flex min-w-0 flex-1 flex-col leading-snug">
              <span className="text-[16px] break-words">{item.name}</span>
              <span className="text-[13px] text-muted-foreground tabular-nums">{line}</span>
            </span>
          </>
        )
        const rowClass = cn(
          'flex min-h-[60px] w-full items-center gap-3 rounded-2xl px-1 py-2 text-left',
          (chosen || current === item.id) && 'bg-primary-soft/60',
        )
        if (selection.active) {
          return (
            <li key={item.id} data-testid="file-row">
              <label htmlFor={`pick-${item.id}`} className={cn(rowClass, 'cursor-pointer')}>
                <Checkbox
                  id={`pick-${item.id}`}
                  className="ml-2 shrink-0"
                  checked={chosen}
                  onChange={() => selection.update((state) => choose(state, items, index, false))}
                />
                {body}
              </label>
            </li>
          )
        }
        return (
          <li key={item.id} data-testid="file-row">
            {item.kind === 'folder' ? (
              <Link to={paths.folder(item.id)} className={rowClass}>
                {body}
                <ChevronRightIcon size={20} className="shrink-0 text-muted-foreground" />
              </Link>
            ) : (
              <button type="button" className={rowClass} onClick={() => onCurrent(item)}>
                {body}
              </button>
            )}
          </li>
        )
      })}
    </ul>
  )
}
