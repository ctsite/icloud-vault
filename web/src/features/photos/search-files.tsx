/**
 * Search over files too (docs/api/library.md, "Search scope"): the choice
 * of what is searched (all, photos, files, each with its count), the files
 * that match as a list (their place in iCloud Drive, when they changed,
 * their size), and, in "All", the first photos as a strip above the files.
 */
import { useQuery } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { libraryApi, libraryKeys } from '@/api/library'
import type { FileSearchRow } from '@/api/types'
import { paths } from '@/app/paths'
import {
  ChevronDownIcon,
  ChevronRightIcon,
  FolderIcon,
  PhotoIcon,
  SearchIcon,
  UsersIcon,
} from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { SegmentedControl } from '@/components/ui/segmented'
import { FileGlyph } from '@/features/files/file-glyph'
import { driveName } from '@/features/files/text'
import { tileLabel } from '@/features/library/grid/format'
import { viewerHref, type ListSource } from '@/features/library/list-source'
import { formatBytes, formatDay, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

import type { SearchTab } from './search-state'

/** All, photos, or files, with how many each finds. */
export interface ScopeCounts {
  photos: number | undefined
  /** Absent when the user has no shared albums: no such choice. */
  shared?: number | undefined
  /** Absent when the user sees no files: no such choice. */
  files?: number | undefined
  /** Which parts there are to choose from. */
  withShared: boolean
  withFiles: boolean
}

/** How many all of them find: the sum once every part has answered. */
function allCount({ photos, shared, files, withShared, withFiles }: ScopeCounts) {
  if (photos === undefined) return undefined
  if (withShared && shared === undefined) return undefined
  if (withFiles && files === undefined) return undefined
  return photos + (withShared ? (shared ?? 0) : 0) + (withFiles ? (files ?? 0) : 0)
}

export function ScopeChoice({
  scope,
  counts,
  onChange,
}: {
  scope: SearchTab
  counts: ScopeCounts
  onChange: (scope: SearchTab) => void
}) {
  const { t } = useTranslation()
  const count = (n: number | undefined) => (n === undefined ? '' : formatNumber(n))
  const label = (text: string, n: string) => (n ? t('{label} {n}', { label: text, n }) : text)
  return (
    <SegmentedControl<SearchTab>
      aria-label={t('What to search')}
      value={scope}
      onValueChange={onChange}
      options={[
        { value: 'all', label: label(t('All'), count(allCount(counts))) },
        { value: 'photos', label: label(t('Photos'), count(counts.photos)) },
        ...(counts.withShared
          ? [{ value: 'shared' as const, label: label(t('Shared albums'), count(counts.shared)) }]
          : []),
        ...(counts.withFiles
          ? [{ value: 'files' as const, label: label(t('Files'), count(counts.files)) }]
          : []),
      ]}
    />
  )
}

/**
 * The phone's choice of what is searched when there are shared albums: a
 * button with the chosen part and its count, opening the parts as a menu.
 */
export function ScopeMenu({
  scope,
  counts,
  onChange,
}: {
  scope: SearchTab
  counts: ScopeCounts
  onChange: (scope: SearchTab) => void
}) {
  const { t } = useTranslation()
  const parts: {
    value: SearchTab
    name: string
    icon: ReactNode
    n: number | undefined
    note?: string
  }[] = [
    { value: 'all', name: t('All'), icon: <SearchIcon size={20} />, n: allCount(counts) },
    { value: 'photos', name: t('Photos'), icon: <PhotoIcon size={20} />, n: counts.photos },
    ...(counts.withShared
      ? [
          {
            value: 'shared' as const,
            name: t('Shared albums'),
            icon: <UsersIcon size={20} />,
            n: counts.shared,
            note: t('Photos not in the library'),
          },
        ]
      : []),
    ...(counts.withFiles
      ? [
          {
            value: 'files' as const,
            name: t('Files'),
            icon: <FolderIcon size={20} />,
            n: counts.files,
          },
        ]
      : []),
  ]
  const chosen = parts.find((part) => part.value === scope) ?? parts[0]
  const shown =
    chosen?.n === undefined
      ? chosen?.name
      : t('{label} {n}', { label: chosen.name, n: formatNumber(chosen.n) })
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          aria-label={t('What to search: {scope}', { scope: shown ?? '' })}
          className="inline-flex h-11 shrink-0 items-center gap-1 rounded-full bg-glass-selected pr-2.5 pl-3.5 text-[14px] font-semibold text-primary shadow-e1 tabular-nums"
        >
          {shown}
          <ChevronDownIcon size={16} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-[280px] max-w-[calc(100vw-32px)]">
        <DropdownMenuRadioGroup
          value={scope}
          onValueChange={(value) => onChange(value as SearchTab)}
        >
          {parts.map((part) => (
            <DropdownMenuRadioItem key={part.value} value={part.value} className="min-h-11">
              {part.icon}
              <span className="flex min-w-0 flex-1 flex-col">
                <span>{part.name}</span>
                {part.note ? (
                  <span className="text-cap text-muted-foreground">{part.note}</span>
                ) : null}
              </span>
              {part.n !== undefined ? (
                <span className="text-sm text-muted-foreground tabular-nums">
                  {formatNumber(part.n)}
                </span>
              ) : null}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** Where a found item is: the drive and the folders down to it. */
function where(t: ReturnType<typeof useTranslation>['t'], row: FileSearchRow): string {
  const [top, ...rest] = row.path
  return [top ? driveName(t, top.name) : '', ...rest.map((c) => c.name)].join(' › ')
}

/** Files and folders found: each opens its preview, or itself in Files. */
export function FileResultList({ rows, label }: { rows: readonly FileSearchRow[]; label: string }) {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  return (
    <ul
      aria-label={label}
      className="m-0 flex list-none flex-col overflow-hidden rounded-[18px] border border-border bg-card p-0"
    >
      {rows.map((row) => {
        const href =
          row.kind === 'folder'
            ? paths.folder(row.id)
            : paths.file(row.id, row.path.at(-1)?.id ?? undefined)
        return (
          <li
            key={row.id}
            className="border-b border-border last:border-b-0"
            data-testid="file-result"
          >
            <Link
              to={href}
              className="flex min-h-[52px] items-center gap-3 px-4 py-2 hover:bg-muted/60"
            >
              <FileGlyph item={row} />
              <span className="flex min-w-0 flex-1 flex-col md:flex-row md:items-center md:gap-4">
                <span className="min-w-0 font-medium break-words md:w-[38%] md:shrink-0">
                  {row.name}
                </span>
                <span className="min-w-0 truncate text-cap text-muted-foreground md:flex-1 md:text-sm">
                  {where(t, row)}
                </span>
              </span>
              {desktop ? (
                <>
                  <span className="w-[120px] shrink-0 text-sm text-muted-foreground tabular-nums">
                    {row.modifiedAt ? formatDay(row.modifiedAt, i18n.language) : '—'}
                  </span>
                  <span className="w-[90px] shrink-0 text-right text-sm text-muted-foreground tabular-nums">
                    {row.kind === 'folder'
                      ? t('{n} items', {
                          count: row.itemCount ?? 0,
                          n: formatNumber(row.itemCount ?? 0),
                          defaultValue_one: '{n} item',
                        })
                      : formatBytes(row.size ?? 0)}
                  </span>
                </>
              ) : null}
            </Link>
          </li>
        )
      })}
    </ul>
  )
}

/** A heading of a part of the results, its count, and "See all" (to its own tab). */
export function ResultsPart({
  id,
  title,
  count,
  note,
  onAll,
}: {
  id: string
  title: string
  count: number
  /** A sentence after the count: what the part is. */
  note?: string
  onAll?: () => void
}) {
  const { t } = useTranslation()
  return (
    <div className="flex items-center gap-3">
      <div className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-3 gap-y-0.5">
        <h3 id={id} className="text-md">
          {title}{' '}
          <span className="text-sm font-normal text-muted-foreground tabular-nums">
            {formatNumber(count)}
          </span>
        </h3>
        {note ? <p className="text-cap text-muted-foreground">{note}</p> : null}
      </div>
      {onAll ? (
        <Button variant="ghost" size="sm" onClick={onAll}>
          {t('See all {n}', { n: formatNumber(count) })}
          <ChevronRightIcon size={16} />
        </Button>
      ) : null}
    </div>
  )
}

/** The first photos that match, as a strip (the "All" tab); the full grid is on the Photos tab. */
export function PhotoStrip({ source, label }: { source: ListSource; label: string }) {
  const { t, i18n } = useTranslation()
  const page = useQuery({
    queryKey: [...libraryKeys.all, 'strip', source],
    queryFn: ({ signal }) => libraryApi.page(source, {}, 14, { signal }),
  })
  const items = page.data?.items ?? []
  return (
    <ul
      aria-label={label}
      className="m-0 flex max-h-[260px] list-none flex-wrap gap-[3px] overflow-hidden p-0"
    >
      {items.map((item) => (
        <li
          key={item.id}
          className="h-[128px] min-w-[64px] grow basis-auto"
          ref={(el) => {
            if (!el) return
            const aspect = item.width / Math.max(1, item.height)
            el.style.flexGrow = String(aspect)
            el.style.width = `${Math.round(128 * aspect)}px`
          }}
        >
          <Link
            to={viewerHref(item.id, source)}
            aria-label={tileLabel(t, item, i18n.language)}
            className="block size-full overflow-hidden bg-photo-placeholder"
          >
            {item.thumb ? (
              <img
                src={`${item.thumb.url}?w=320`}
                alt=""
                loading="lazy"
                className="size-full object-cover"
              />
            ) : null}
          </Link>
        </li>
      ))}
    </ul>
  )
}
