/**
 * A grid of a library list. This is the simple stand-in every page can use
 * now: pages load as the end comes into view, items are grouped under the
 * day of the list's order, and each opens the viewer in this list. The
 * timeline's virtualised grid replaces it behind the same props.
 */
import { useInfiniteQuery } from '@tanstack/react-query'
import { useEffect, useRef, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { libraryApi, libraryKeys, useLibraryEvents } from '@/api/library'
import type { AssetSummary } from '@/api/types'
import { formatDate } from '@/lib/format'

import { orderDay, sourceOrder, viewerHref, type ListSource } from './list-source'

export interface PhotoGridProps {
  source: ListSource
  /** The grid's accessible name (the page's title, usually). */
  label: string
  /** Groups under the day of the list's order (default), or none (an album in its order). */
  grouping?: 'day' | 'none'
  /** Replaces a group's heading (the trash: removal day and days left). */
  header?: (day: string, items: readonly AssetSummary[]) => ReactNode
  /** Where an item opens; the viewer in this list by default. */
  itemHref?: (item: AssetSummary) => string
  /** Shown when the list is empty. */
  empty?: ReactNode
}

export function PhotoGrid({
  source,
  label,
  grouping = 'day',
  header,
  itemHref,
  empty,
}: PhotoGridProps) {
  const { t, i18n } = useTranslation()
  useLibraryEvents()
  const pages = useInfiniteQuery({
    queryKey: libraryKeys.pages(source),
    queryFn: ({ signal, pageParam }) =>
      libraryApi.page(source, pageParam ? { after: pageParam } : {}, 120, { signal }),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next,
  })
  const end = useRef<HTMLDivElement>(null)
  const { hasNextPage, isFetchingNextPage, fetchNextPage } = pages
  useEffect(() => {
    const node = end.current
    if (!node || !hasNextPage) return
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting) && !isFetchingNextPage) void fetchNextPage()
    })
    observer.observe(node)
    return () => observer.disconnect()
  }, [hasNextPage, isFetchingNextPage, fetchNextPage])

  const items = pages.data?.pages.flatMap((page) => page.items) ?? []
  if (pages.isSuccess && items.length === 0) return <>{empty}</>
  const order = sourceOrder(source)
  const groups: { day: string; items: AssetSummary[] }[] = []
  for (const item of items) {
    const day = grouping === 'none' ? '' : orderDay(item, order)
    const last = groups.at(-1)
    if (last?.day === day) last.items.push(item)
    else groups.push({ day, items: [item] })
  }
  const href = itemHref ?? ((item: AssetSummary) => viewerHref(item.id, source))
  return (
    <section aria-label={label} aria-busy={pages.isPending || isFetchingNextPage}>
      {groups.map((group) => (
        <div key={group.day || 'all'} className="mb-4">
          {grouping === 'day' ? (
            header ? (
              header(group.day, group.items)
            ) : (
              <h2 className="py-2 text-sm font-semibold">
                {formatDate(`${group.day}T12:00:00`, i18n.language)}
              </h2>
            )
          ) : null}
          <ul className="flex flex-wrap gap-0.5">
            {group.items.map((item) => (
              <li
                key={item.id}
                className="h-[120px] grow"
                style={{ flexBasis: `${(120 * item.width) / item.height}px` }}
              >
                <Link
                  to={href(item)}
                  className="block size-full"
                  style={{ backgroundColor: item.color }}
                  aria-label={t('Open the item of {when}', {
                    when: formatDate(item.localTime, i18n.language),
                  })}
                >
                  {item.thumb ? (
                    <img
                      alt=""
                      loading="lazy"
                      decoding="async"
                      className="size-full object-cover"
                      src={`${item.thumb.url}?w=${item.thumb.widths[1] ?? item.thumb.widths[0] ?? 320}`}
                    />
                  ) : null}
                </Link>
              </li>
            ))}
          </ul>
        </div>
      ))}
      <div ref={end} />
    </section>
  )
}
