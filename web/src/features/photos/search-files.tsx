/**
 * Search over files too (docs/api/library.md, "Search scope"): the choice
 * of what is searched (all, photos, files, each with its count), the files
 * that match as a list (their place in iCloud Drive, when they changed,
 * their size), and, in "All", the first photos as a strip above the files.
 */
import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { libraryApi, libraryKeys } from '@/api/library'
import type { FileSearchRow, SearchScope } from '@/api/types'
import { paths } from '@/app/paths'
import { ChevronRightIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { SegmentedControl } from '@/components/ui/segmented'
import { FileGlyph } from '@/features/files/file-glyph'
import { driveName } from '@/features/files/text'
import { tileLabel } from '@/features/library/grid/format'
import { viewerHref, type ListSource } from '@/features/library/list-source'
import { formatBytes, formatDay, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

/** All, photos, or files, with how many each finds. */
export function ScopeChoice({
  scope,
  photos,
  files,
  onChange,
}: {
  scope: SearchScope
  photos: number | undefined
  files: number | undefined
  onChange: (scope: SearchScope) => void
}) {
  const { t } = useTranslation()
  const count = (n: number | undefined) => (n === undefined ? '' : formatNumber(n))
  const label = (text: string, n: string) => (n ? t('{label} {n}', { label: text, n }) : text)
  const all = photos !== undefined && files !== undefined ? photos + files : undefined
  return (
    <SegmentedControl<SearchScope>
      aria-label={t('What to search')}
      value={scope}
      onValueChange={onChange}
      options={[
        { value: 'all', label: label(t('All'), count(all)) },
        { value: 'photos', label: label(t('Photos'), count(photos)) },
        { value: 'files', label: label(t('Files'), count(files)) },
      ]}
    />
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
  onAll,
}: {
  id: string
  title: string
  count: number
  onAll?: () => void
}) {
  const { t } = useTranslation()
  return (
    <div className="flex items-center gap-3">
      <h3 id={id} className="flex-1 text-md">
        {title}{' '}
        <span className="text-sm font-normal text-muted-foreground tabular-nums">
          {formatNumber(count)}
        </span>
      </h3>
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
