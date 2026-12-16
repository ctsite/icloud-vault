/**
 * The photo grid every list of the album site uses (the timeline, albums,
 * search, hidden photos, the trash, what left iCloud).
 *
 * - Layout: justified rows on desktops, square cells on phones, laid out
 *   from each item's size before any image loads. Only the rows near the
 *   window are in the page, so the page stays light at 150,000 items.
 * - Height: the whole list's height comes from the bucket counts; a group
 *   that has not loaded is estimated and corrected when its items arrive,
 *   keeping the item on screen where it was.
 * - Loading: blocks of whole days near the window, cancelled when they
 *   scroll away first; no thumbnails while a fling is fast.
 * - Selection (with `selection`): checkboxes on hover, click, shift-click,
 *   drag, long-press on phones, a whole group from its heading; the keyboard
 *   moves between tiles (arrows, Home, End, Page Up/Down), Enter opens, Space
 *   selects, Escape leaves selection mode.
 * - Back and forward return to the same place; coming back from the viewer
 *   brings the item it showed last into view.
 */
import { useQueryClient } from '@tanstack/react-query'
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react'
import { useTranslation } from 'react-i18next'
import { NavigationType, useLocation, useNavigate, useNavigationType } from 'react-router'

import { errorMessage } from '@/api/errors'
import { libraryApi, useLibraryEvents } from '@/api/library'
import type { AssetSummary, BucketList, Language } from '@/api/types'
import { BootSheet } from '@/components/shell/boot-frame'
import { Button } from '@/components/ui/button'
import { ErrorState } from '@/components/ui/states'
import { useIsDesktop } from '@/lib/hooks'
import { placeText } from '@/lib/place'
import { alignSweeps } from '@/lib/sweep'
import { cn } from '@/lib/utils'

import { blockQuery, cachedBlock, useBlockData, useListBuckets } from './grid/data'
import { GridEngine } from './grid/engine'
import { tileLabel } from './grid/format'
import {
  memoryOf,
  savedScroll,
  savedSize,
  saveScroll,
  saveSize,
  type Anchor,
  type GridSize,
} from './grid/memory'
import {
  blocksBetween,
  gridSizes,
  phoneColumns,
  rowTargets,
  sectionOf,
  type Heading,
  type Metrics,
  type MonthMark,
} from './grid/model'
import { placeholderShape, placeholderStyle } from './grid/placeholder'
import { Scrubber } from './grid/scrubber'
import { MonthBanner, SectionHeader } from './grid/section-header'
import {
  dragRange,
  rangeBounds,
  selectRange,
  setMany,
  toggle,
  type GridSelection,
  type SelectionState,
} from './grid/selection'
import { Tile } from './grid/tile'
import {
  lastViewed,
  orderDay,
  sourceKey,
  sourceOrder,
  viewerHref,
  type ListSource,
} from './list-source'

export type { GridSize } from './grid/memory'

/** A group of the page's own (a shared album's batch): where it starts in the list, and its name. */
export interface GridGroup {
  key: string
  count: number
  /** The cursor of the page that begins with the group (`after`). */
  after: string
  /** For its select controls ("Select all items of …"). */
  name: string
}

export interface PhotoGridProps {
  source: ListSource
  /** The grid's accessible name (the page's title, usually). */
  label: string
  /** Groups under the day of the list's order (default), or none (an album in its order). */
  grouping?: 'day' | 'none'
  /**
   * Replaces a group's title (the trash: removal day and days left). It is
   * shown in the group's one-line heading, beside the grid's own controls;
   * `items` is empty until the group's items have arrived. With it, groups
   * stay days at every size (`day` is always `YYYY-MM-DD`).
   */
  header?: (day: string, items: readonly AssetSummary[]) => ReactNode
  /**
   * The page's own groups in place of the list's days (a shared album's
   * batches, all or some): each starts at its own cursor and is fetched on
   * its own, so they need not follow one another in the list. `header` is
   * given a group's key. No scrubber.
   */
  groups?: readonly GridGroup[]
  /**
   * The timeline's look: a month's name in large type above its first day,
   * and each day as one line under it (date and weekday, place, count).
   */
  monthHeadings?: boolean
  /** Where an item opens; the viewer in this list by default. */
  itemHref?: (item: AssetSummary) => string
  /** Shown when the list is empty. */
  empty?: ReactNode
  /** The page's selection (`useGridSelection()`); without it the grid has no selection mode. */
  selection?: GridSelection
  /** Tile size (the page's control); pinching on phones asks for another through `onSizeChange`. */
  size?: GridSize
  onSizeChange?: (size: GridSize) => void
  /** Content above the photos, beside the scrubber: the page's title and filters. */
  top?: ReactNode
  /** The month scrubber (dated lists only; default on). */
  scrubber?: boolean
  /**
   * A short label in an item's bottom-right corner, in place of a video's
   * length (the trash: days left). Give the same in the group's heading for
   * screen readers: tiles are named by their kind and date.
   */
  corner?: (item: AssetSummary) => string | null
}

function metricsFor(
  desktop: boolean,
  size: GridSize,
  width: number,
  dated: boolean,
  months: boolean,
): Metrics {
  // Photos are the content: 3 px between them (2 on phones), no frames.
  const tiles: Metrics['tiles'] = desktop
    ? { kind: 'justified', target: rowTargets[size], gap: 3 }
    : { kind: 'square', columns: phoneColumns[size], gap: 2 }
  if (!dated) return { width, tiles, header: 0, spacing: tiles.gap }
  return {
    width,
    tiles,
    header: 44,
    spacing: desktop ? 16 : 4,
    banner: months ? (desktop ? 78 : 64) : 0,
  }
}

export function PhotoGrid(props: PhotoGridProps) {
  const groups = props.groups
  // Other groups are another list (its own place to come back to).
  const list = sourceKey(props.source) + (groups ? `|${groups.map((g) => g.key).join(',')}` : '')
  return <GridView key={list} list={list} {...props} />
}

interface Drag {
  start: number
  selected: boolean
  base: SelectionState
  moved: boolean
  x: number
  y: number
}

const noBlocks: never[] = []

function GridView({
  list,
  source,
  label,
  grouping = 'day',
  header,
  groups,
  itemHref,
  empty,
  selection,
  size,
  onSizeChange,
  top,
  scrubber = true,
  corner,
  monthHeadings = false,
}: PhotoGridProps & { list: string }) {
  const { t, i18n } = useTranslation()
  const language: Language = i18n.language === 'zh-TW' ? 'zh-TW' : 'en'
  const client = useQueryClient()
  const navigate = useNavigate()
  const location = useLocation()
  const navigationType = useNavigationType()
  const desktop = useIsDesktop()
  useLibraryEvents()

  /** A tile's name; a corner label is on the photo, so it is in the name too. */
  const tileName = (item: AssetSummary) => {
    const name = tileLabel(t, item, language)
    const label = corner?.(item)
    return label ? t('{photo}, {corner}', { photo: name, corner: label }) : name
  }

  // Grouped by day, or by the page's own groups (headed the same way, no scrubber).
  const dated = grouping === 'day' && !groups
  const headed = dated || !!groups
  const buckets = useListBuckets(source, dated, !groups)
  const own = useMemo<BucketList | null>(
    () =>
      groups
        ? {
            granularity: 'day',
            buckets: groups.map((g) => ({ key: g.key, count: g.count, start: g.after })),
            total: groups.reduce((sum, g) => sum + g.count, 0),
          }
        : null,
    [groups],
  )
  const groupNames = useMemo(() => new Map(groups?.map((g) => [g.key, g.name])), [groups])
  const listData = own ?? buckets.data
  const [ownSize, setOwnSize] = useState<GridSize>(savedSize)
  const gridSize = size ?? ownSize
  const changeSize = useCallback(
    (next: GridSize) => {
      saveSize(next)
      setOwnSize(next)
      onSizeChange?.(next)
    },
    [onSizeChange],
  )

  const container = useRef<HTMLElement>(null)
  // The section itself, as state: it is not drawn while the list failed to
  // load or is empty, and the effects that measure it and listen on it start
  // again when it comes (after "Try again", or when the first items arrive).
  const [sectionNode, setSectionNode] = useState<HTMLElement | null>(null)
  const sectionRef = useCallback((element: HTMLElement | null) => {
    container.current = element
    setSectionNode(element)
  }, [])
  const [width, setWidth] = useState(0)
  /** The grid's left edge on the screen (the placeholders' light lines up with the screen). */
  const [left, setLeft] = useState(0)
  useLayoutEffect(() => {
    const element = container.current
    if (!element) return
    const measure = () => {
      setWidth(Math.floor(element.clientWidth))
      setLeft(Math.round(element.getBoundingClientRect().left))
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    return () => observer.disconnect()
  }, [sectionNode])

  // Zoomed out, groups are months; a page's own heading always gets its day.
  const heading: Heading = !headed
    ? 'none'
    : gridSize === 'small' && !header && !groups
      ? 'month'
      : 'day'
  // The months' large headings only with day headings (not zoomed out to months).
  const banners = monthHeadings && !header && heading === 'day'
  const metrics = useMemo(
    () => metricsFor(desktop, gridSize, width, headed, banners),
    [desktop, gridSize, width, headed, banners],
  )
  const [engine] = useState(
    () => new GridEngine(memoryOf(list), (block) => cachedBlock(client, source, block)),
  )
  const ready = !!listData && width > 0
  if (listData && width > 0) {
    engine.configure({
      buckets: listData.buckets,
      dated: headed,
      apart: !!groups,
      heading,
      metrics,
    })
  }

  // The window over the grid, in steps of a quarter window, so scrolling re-renders only now and then
  // (`at`: where it was exactly at the last step, for the placeholders' light).
  const [view, setView] = useState(() => ({
    top: 0,
    height: window.innerHeight || 800,
    at: Number.NaN,
  }))
  const [fast, setFast] = useState(false)
  const anchor = useRef<Anchor | null>(null)
  const [, redraw] = useReducer((n: number) => n + 1, 0)
  const pendingCorrection = useRef(false)
  const viewNow = useCallback(() => {
    const rect = container.current?.getBoundingClientRect()
    return { top: rect ? -rect.top : 0, height: window.innerHeight }
  }, [])

  const step = Math.max(100, Math.round(view.height / 4))
  const overscan = fast ? view.height * 0.5 : view.height
  const renderTop = view.top - overscan
  const renderBottom = view.top + step + view.height + overscan
  const [first, last] = ready ? engine.positions.between(renderTop, renderBottom) : [0, 0]
  const [dataFirst, dataLast] = ready
    ? engine.positions.between(
        fast ? view.top : view.top - view.height,
        view.top + step + view.height * (fast ? 1 : 2),
      )
    : [0, 0]
  const version = engine.version
  const inView = useMemo(() => {
    const from = engine.sections[dataFirst]
    const to = engine.sections[dataLast - 1]
    if (!ready || !from || !to) return noBlocks
    return blocksBetween(engine.blocks, from.first, to.first + to.count - 1)
    // The sections and blocks change only with the engine's version.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ready, dataFirst, dataLast, version])
  const { fetching } = useBlockData(source, engine.blocks, fast ? noBlocks : inView)
  if (ready) {
    engine.ingest(inView)
    engine.prune(first, last)
  }

  // Keep the anchored item where it was when heights change (or after a jump).
  const corrected = useRef(-1)
  const pinned = useRef(false)
  const unpin = useRef(0)
  /** Where the grid itself last scrolled the window to: any other position is the person's doing. */
  const ownScroll = useRef<number | null>(null)
  useLayoutEffect(() => {
    if (!ready) return
    if (corrected.current === engine.version && !pendingCorrection.current) return
    corrected.current = engine.version
    pendingCorrection.current = false
    const point = anchor.current
    const element = container.current
    if (!point || !element) return
    if (point.fraction < 0 && point.section === engine.sections[0]?.key && point.offset >= 0) return
    const y = engine.anchorY(point)
    if (y === null) return
    const delta = element.getBoundingClientRect().top + y - point.offset
    if (Math.abs(delta) >= 1) window.scrollBy(0, delta)
    ownScroll.current = window.scrollY
    // A jump's target stays the anchor while the groups around it arrive, until the person scrolls.
    if (pinned.current) {
      window.clearTimeout(unpin.current)
      unpin.current = window.setTimeout(() => {
        if (engine.settles(point)) pinned.current = false
      }, 1500)
    }
  })

  /**
   * Scrolls so that `point` is at its offset below the window's top, and
   * keeps it there (the scrolling this causes does not replace it) until it
   * is exact or the person scrolls.
   */
  const goTo = useCallback((point: Anchor) => {
    anchor.current = point
    pinned.current = true
    pendingCorrection.current = true
    redraw()
  }, [])
  useEffect(() => {
    // The browser's own scroll restoration would fight the grid's on back and forward.
    window.history.scrollRestoration = 'manual'
    const release = () => {
      pinned.current = false
    }
    const options = { passive: true, capture: true }
    window.addEventListener('wheel', release, options)
    window.addEventListener('touchstart', release, options)
    window.addEventListener('keydown', release, options)
    window.addEventListener('mousedown', release, options)
    return () => {
      window.removeEventListener('wheel', release, options)
      window.removeEventListener('touchstart', release, options)
      window.removeEventListener('keydown', release, options)
      window.removeEventListener('mousedown', release, options)
    }
  }, [])

  // Scrolling: where the window is, how fast it moves, and the item to keep in place.
  const opened = useRef<string | null>(null)
  const save = useCallback(() => {
    // Where the window is now (nothing may have scrolled since the list arrived).
    const element = container.current
    if (element && !pinned.current) {
      anchor.current = engine.anchorAt(-element.getBoundingClientRect().top) ?? anchor.current
    }
    if (anchor.current) {
      saveScroll(location.key, { list, anchor: anchor.current, opened: opened.current })
    }
  }, [engine, list, location.key])
  useEffect(() => {
    let frame = 0
    let lastY = window.scrollY
    let lastTime = performance.now()
    let speed = 0
    let idle = 0
    let saving = 0
    const tick = () => {
      frame = 0
      const element = container.current
      if (!element) return
      const now = performance.now()
      const moved = Math.abs(window.scrollY - lastY)
      speed = speed * 0.5 + (moved / Math.max(1, now - lastTime)) * 0.5
      lastY = window.scrollY
      lastTime = now
      if (speed > 3) setFast(true)
      else if (speed < 1) setFast(false)
      window.clearTimeout(idle)
      idle = window.setTimeout(() => {
        speed = 0
        setFast(false)
        // Still again: the placeholders' light goes on, on its common clock.
        if (element.dataset.moving !== undefined) {
          delete element.dataset.moving
          alignSweeps(element)
        }
      }, 150)
      const top = -element.getBoundingClientRect().top
      const height = window.innerHeight
      // A jump's target is kept until the person scrolls, by any means (the
      // scroll bar and scripts send no wheel, touch or key): then the item
      // they scrolled to is the one to keep in place.
      if (
        pinned.current &&
        ownScroll.current !== null &&
        Math.abs(window.scrollY - ownScroll.current) > 2
      ) {
        pinned.current = false
      }
      if (!pinned.current) anchor.current = engine.anchorAt(top) ?? anchor.current
      const quantum = Math.max(100, Math.round(height / 4))
      const snapped = Math.floor(top / quantum) * quantum
      setView((prev) =>
        prev.top === snapped && prev.height === height && !Number.isNaN(prev.at)
          ? prev
          : { top: snapped, height, at: top },
      )
      window.clearTimeout(saving)
      saving = window.setTimeout(save, 200)
    }
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(tick)
    }
    // While the page scrolls, the placeholders' light rests (boot.css): placeholders pass by.
    const onMove = () => {
      const element = container.current
      if (element && element.dataset.moving === undefined) element.dataset.moving = ''
      onScroll()
    }
    window.addEventListener('scroll', onMove, { passive: true })
    window.addEventListener('resize', onScroll)
    onScroll()
    return () => {
      cancelAnimationFrame(frame)
      window.clearTimeout(idle)
      window.clearTimeout(saving)
      window.removeEventListener('scroll', onMove)
      window.removeEventListener('resize', onScroll)
      save()
    }
  }, [engine, save])

  // Back and forward: the same place again; from the viewer, the item it showed last.
  const [restore] = useState(() =>
    navigationType === NavigationType.Pop ? savedScroll(location.key, list) : null,
  )
  const [active, setActive] = useState(0)
  const pendingFocus = useRef<number | null>(null)

  const findLoaded = useCallback(
    (id: string): number | null => {
      for (const block of engine.blocks) {
        const data = engine.block(block)
        const k = data?.items.findIndex((item) => item.id === id) ?? -1
        if (k >= 0) return block.first + k
      }
      return null
    },
    [engine],
  )

  const loadBlocks = useCallback(
    async (from: number, to: number) => {
      const blocks = blocksBetween(engine.blocks, from, to)
      await Promise.all(
        blocks.map((block) => client.query(blockQuery(client, source, engine.blocks, block))),
      )
      if (engine.ingest(blocks)) redraw()
    },
    [client, engine, source],
  )

  /** Finds an item by id (loading its group), then scrolls it into the middle of the window. */
  const reveal = useCallback(
    async (id: string, focus: boolean) => {
      let index = findLoaded(id)
      const page =
        index === null ? await libraryApi.page(source, { around: id }, 1).catch(() => null) : null
      if (index === null && typeof page?.offset === 'number') {
        // The page says where the item is: load its block.
        await loadBlocks(page.offset, page.offset)
        index = findLoaded(id)
      }
      if (index === null && dated) {
        const item = page?.items.find((it) => it.id === id)
        if (!item) return
        // Without an offset: its day, then the day's items.
        const day = orderDay(item, sourceOrder(source))
        const i = engine.sectionIndex(heading === 'month' ? day.slice(0, 7) : day)
        const section = i === undefined ? undefined : engine.sections[i]
        if (!section) return
        await loadBlocks(section.first, section.first + section.count - 1)
        index = findLoaded(id)
      } else if (index === null) {
        // An album in its own order: walk its runs from the start.
        for (const block of engine.blocks.slice(0, 40)) {
          await loadBlocks(block.first, block.first)
          index = findLoaded(id)
          if (index !== null) break
        }
      }
      if (index === null) return
      const i = sectionOf(engine.sections, index)
      const section = engine.sections[i]
      const place = engine.itemY(index)
      if (!section || !place) return
      const { top, height } = viewNow()
      if (place.top >= top + 8 && place.top + place.height <= top + height - 8) {
        // Already in view.
      } else {
        goTo({
          section: section.key,
          id,
          within: index - section.first,
          fraction: 0,
          offset: Math.max(16, Math.round((height - place.height) / 2)),
        })
      }
      setActive(index)
      if (focus) pendingFocus.current = index
    },
    [dated, engine, findLoaded, goTo, heading, loadBlocks, source, viewNow],
  )

  const restored = useRef(false)
  useLayoutEffect(() => {
    if (!ready || restored.current) return
    // The scrubber may just have narrowed the grid: restore at the width it keeps
    // (the next render), so that what is in view is judged by the final rows.
    const element = container.current
    if (element && Math.floor(element.clientWidth) !== width) return
    restored.current = true
    if (restore) goTo(restore.anchor)
    const viewed = lastViewed(source)
    // Back from the viewer: the item it showed last (it may have moved on from the one opened).
    if (viewed && restore?.opened) queueMicrotask(() => void reveal(viewed, true))
  }, [ready, width, restore, goTo, reveal, source])

  // Selection and pointer handling for every tile, on the grid itself.
  const latest = useRef({ selection, navigate, itemHref, source, gridSize, changeSize })
  useLayoutEffect(() => {
    latest.current = { selection, navigate, itemHref, source, gridSize, changeSize }
  })
  const suppressClick = useRef(false)

  const openItem = useCallback(
    (item: AssetSummary) => {
      opened.current = item.id
      save()
      const { navigate: go, itemHref: href, source: from } = latest.current
      void go(href ? href(item) : viewerHref(item.id, from))
    },
    [save],
  )

  const selectTo = useCallback(
    async (index: number) => {
      const current = latest.current.selection
      if (!current) return
      const [from, to] = rangeBounds(current.anchor, index)
      if (blocksBetween(engine.blocks, from, to).some((b) => !engine.block(b))) {
        await loadBlocks(from, to)
      }
      latest.current.selection?.update((s) => selectRange(s, (i) => engine.itemAt(i), index))
    },
    [engine, loadBlocks],
  )

  const toggleAt = useCallback(
    (index: number) => {
      const item = engine.itemAt(index)
      if (item) latest.current.selection?.update((s) => toggle(s, item, index))
    },
    [engine],
  )

  /** The tile below or above (nearest the middle of this one), the next or previous one, or a window away. */
  const neighbour = useCallback(
    (index: number, key: string): number | null => {
      const total = engine.total
      if (key === 'ArrowRight') return Math.min(total - 1, index + 1)
      if (key === 'ArrowLeft') return Math.max(0, index - 1)
      if (key === 'Home') return 0
      if (key === 'End') return total - 1
      const i = sectionOf(engine.sections, index)
      const section = engine.sections[i]
      const layout = engine.layoutOf(i)
      if (!section || !layout) return null
      const within = index - section.first
      const r = layout.rows.findIndex((row, n) => {
        const next = layout.rows[n + 1]
        return row.start <= within && (!next || next.start > within)
      })
      const row = layout.rows[r]
      if (!row) return null
      const k = within - row.start
      const middle = (row.x[k] ?? 0) + (row.width[k] ?? 0) / 2
      const pick = (s: number, rowIndex: number): number | null => {
        const target = engine.sections[s]
        if (!target) return null
        const targetLayout = engine.layoutOf(s)
        if (!targetLayout) return rowIndex < 0 ? target.first + target.count - 1 : target.first
        const targetRow = targetLayout.rows[rowIndex < 0 ? targetLayout.rows.length - 1 : rowIndex]
        if (!targetRow) return null
        let best = 0
        let distance = Number.POSITIVE_INFINITY
        targetRow.x.forEach((x, j) => {
          const d = Math.abs(x + (targetRow.width[j] ?? 0) / 2 - middle)
          if (d < distance) {
            distance = d
            best = j
          }
        })
        return target.first + targetRow.start + best
      }
      if (key === 'ArrowDown') {
        if (r + 1 < layout.rows.length) return pick(i, r + 1)
        return i + 1 < engine.sections.length ? pick(i + 1, 0) : null
      }
      if (key === 'ArrowUp') {
        if (r > 0) return pick(i, r - 1)
        return i > 0 ? pick(i - 1, -1) : null
      }
      if (key === 'PageDown' || key === 'PageUp') {
        const { height } = viewNow()
        const y = Math.max(
          0,
          engine.bodyTop(i) + row.top + (key === 'PageDown' ? height - 120 : 120 - height),
        )
        const s = engine.positions.at(y)
        const targetLayout = engine.layoutOf(s)
        if (!targetLayout) return engine.sections[s]?.first ?? null
        const found = targetLayout.rows.findIndex(
          (tr) => engine.bodyTop(s) + tr.top + tr.height > y,
        )
        return pick(s, found < 0 ? targetLayout.rows.length - 1 : found)
      }
      return null
    },
    [engine, viewNow],
  )

  const moveFocus = useCallback(
    (index: number) => {
      setActive(index)
      pendingFocus.current = index
      const section = engine.sections[sectionOf(engine.sections, index)]
      if (!section) return
      const place = engine.itemY(index)
      const { top, height } = viewNow()
      if (!place) {
        goTo({ section: section.key, id: null, within: 0, fraction: -1, offset: 56 })
        return
      }
      const point = {
        section: section.key,
        id: engine.itemAt(index)?.id ?? null,
        within: index - section.first,
        fraction: 0,
      }
      const bottomRoom = desktop ? 24 : 110
      if (place.top < top + 8) goTo({ ...point, offset: Math.min(56, height / 4) })
      else if (place.top + place.height > top + height - bottomRoom) {
        goTo({ ...point, offset: Math.max(8, height - place.height - bottomRoom) })
      } else redraw()
    },
    [desktop, engine, goTo, viewNow],
  )

  useEffect(() => {
    const element = container.current
    if (!element) return
    const tileOf = (target: EventTarget | null) =>
      target instanceof Element ? target.closest<HTMLElement>('[data-index]') : null
    const indexOf = (tile: HTMLElement) => Number(tile.dataset.index)

    const onClick = (event: MouseEvent) => {
      const tile = tileOf(event.target)
      if (!tile) return
      if (suppressClick.current) {
        suppressClick.current = false
        event.preventDefault()
        return
      }
      const index = indexOf(tile)
      const item = engine.itemAt(index)
      if (!item) return
      const current = latest.current.selection
      if (current?.active) {
        event.preventDefault()
        if (event.shiftKey) void selectTo(index)
        else toggleAt(index)
        return
      }
      if (current && event.target instanceof Element && event.target.closest('[data-check]')) {
        event.preventDefault()
        toggleAt(index)
        return
      }
      if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
        return
      }
      event.preventDefault()
      openItem(item)
    }

    const onKeyDown = (event: KeyboardEvent) => {
      const tile = tileOf(event.target)
      if (!tile) return
      const index = indexOf(tile)
      const current = latest.current.selection
      if (event.key === ' ' && current) {
        event.preventDefault()
        if (event.shiftKey && current.active) void selectTo(index)
        else toggleAt(index)
        return
      }
      if (event.key === 'Enter' && current?.active) {
        event.preventDefault()
        const item = engine.itemAt(index)
        if (item) openItem(item)
        return
      }
      if (event.key === 'Escape' && current?.active) {
        event.preventDefault()
        current.exit()
        return
      }
      if (event.altKey || event.metaKey || event.ctrlKey) return
      const target = neighbour(index, event.key)
      if (target === null) return
      event.preventDefault()
      if (target !== index) moveFocus(target)
    }
    const onKeyUp = (event: KeyboardEvent) => {
      // A button would also toggle on the key's release.
      if (event.key === ' ' && latest.current.selection && tileOf(event.target)) {
        event.preventDefault()
      }
    }

    const onFocusIn = (event: FocusEvent) => {
      const tile = tileOf(event.target)
      if (tile) setActive(indexOf(tile))
    }

    let drag: Drag | null = null
    let press = 0
    let pressAt: { x: number; y: number } | null = null
    let pointer = { x: 0, y: 0 }
    let scrolling = 0

    const dragTo = (x: number, y: number) => {
      if (!drag) return
      const hit = tileOf(document.elementFromPoint(x, y))
      if (!hit) return
      const index = indexOf(hit)
      if (index === drag.start && !drag.moved) return
      drag.moved = true
      const { start, selected, base } = drag
      latest.current.selection?.update(() =>
        dragRange(base, (i) => engine.itemAt(i), start, index, selected),
      )
    }
    const autoScroll = () => {
      scrolling = 0
      if (!drag) return
      const edge = 64
      const speed =
        pointer.y < edge
          ? -Math.ceil((edge - pointer.y) / 4)
          : pointer.y > window.innerHeight - edge
            ? Math.ceil((pointer.y - window.innerHeight + edge) / 4)
            : 0
      if (speed !== 0) {
        window.scrollBy(0, speed * 2)
        dragTo(pointer.x, pointer.y)
        scrolling = requestAnimationFrame(autoScroll)
      }
    }

    const onPointerDown = (event: PointerEvent) => {
      // A new press: whatever the last one swallowed is done.
      suppressClick.current = false
      const tile = tileOf(event.target)
      const current = latest.current.selection
      if (!tile || !current) return
      const index = indexOf(tile)
      const item = engine.itemAt(index)
      if (!item) return
      if (event.pointerType === 'mouse') {
        if (event.button !== 0 || !current.active || event.shiftKey) return
        drag = {
          start: index,
          selected: !current.has(item.id),
          base: current,
          moved: false,
          x: event.clientX,
          y: event.clientY,
        }
        return
      }
      // Touch: a long press selects (and starts selection mode).
      pressAt = { x: event.clientX, y: event.clientY }
      window.clearTimeout(press)
      press = window.setTimeout(() => {
        press = 0
        pressAt = null
        suppressClick.current = true
        latest.current.selection?.update((s) =>
          s.active && s.items.has(item.id) ? s : toggle(s, item, index),
        )
        if ('vibrate' in navigator) navigator.vibrate(12)
      }, 480)
    }
    const onPointerMove = (event: PointerEvent) => {
      if (pressAt && Math.hypot(event.clientX - pressAt.x, event.clientY - pressAt.y) > 10) {
        window.clearTimeout(press)
        pressAt = null
      }
      if (!drag || (event.buttons & 1) === 0) return
      pointer = { x: event.clientX, y: event.clientY }
      if (!drag.moved && Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 6) return
      dragTo(event.clientX, event.clientY)
      if (!scrolling) scrolling = requestAnimationFrame(autoScroll)
    }
    const onPointerUp = () => {
      window.clearTimeout(press)
      pressAt = null
      if (drag?.moved) suppressClick.current = true
      drag = null
    }
    const onPointerCancel = () => {
      window.clearTimeout(press)
      pressAt = null
      drag = null
    }
    const onContextMenu = (event: MouseEvent) => {
      // The long press that selects does not also open the browser's menu.
      if (suppressClick.current && tileOf(event.target)) event.preventDefault()
    }
    const onDragStart = (event: DragEvent) => {
      if (tileOf(event.target)) event.preventDefault()
    }

    // Pinch on phones: more or fewer columns.
    let pinch: { distance: number; done: boolean } | null = null
    const spread = (touches: TouchList) => {
      const a = touches[0]
      const b = touches[1]
      return a && b ? Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY) : 0
    }
    const onTouchStart = (event: TouchEvent) => {
      pinch = event.touches.length === 2 ? { distance: spread(event.touches), done: false } : null
      if (pinch) {
        window.clearTimeout(press)
        pressAt = null
      }
    }
    const onTouchMove = (event: TouchEvent) => {
      if (!pinch || pinch.done || event.touches.length !== 2) return
      const ratio = spread(event.touches) / Math.max(1, pinch.distance)
      const { gridSize: now, changeSize: change } = latest.current
      const at = gridSizes.indexOf(now)
      const next = ratio > 1.25 ? gridSizes[at + 1] : ratio < 0.8 ? gridSizes[at - 1] : undefined
      if (next) {
        pinch.done = true
        change(next)
      }
    }

    element.addEventListener('click', onClick)
    element.addEventListener('keydown', onKeyDown)
    element.addEventListener('keyup', onKeyUp)
    element.addEventListener('focusin', onFocusIn)
    element.addEventListener('pointerdown', onPointerDown)
    window.addEventListener('pointermove', onPointerMove)
    window.addEventListener('pointerup', onPointerUp)
    window.addEventListener('pointercancel', onPointerCancel)
    element.addEventListener('contextmenu', onContextMenu)
    element.addEventListener('dragstart', onDragStart)
    element.addEventListener('touchstart', onTouchStart, { passive: true })
    element.addEventListener('touchmove', onTouchMove, { passive: true })
    return () => {
      window.clearTimeout(press)
      cancelAnimationFrame(scrolling)
      element.removeEventListener('click', onClick)
      element.removeEventListener('keydown', onKeyDown)
      element.removeEventListener('keyup', onKeyUp)
      element.removeEventListener('focusin', onFocusIn)
      element.removeEventListener('pointerdown', onPointerDown)
      window.removeEventListener('pointermove', onPointerMove)
      window.removeEventListener('pointerup', onPointerUp)
      window.removeEventListener('pointercancel', onPointerCancel)
      element.removeEventListener('contextmenu', onContextMenu)
      element.removeEventListener('dragstart', onDragStart)
      element.removeEventListener('touchstart', onTouchStart)
      element.removeEventListener('touchmove', onTouchMove)
    }
  }, [engine, moveFocus, neighbour, openItem, selectTo, toggleAt, sectionNode])

  // Escape leaves selection mode from anywhere on the page (not from a dialog or menu).
  const selecting = !!selection?.active
  useEffect(() => {
    if (!selecting) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return
      if (document.querySelector('[role="dialog"], [role="menu"], [role="alertdialog"]')) return
      latest.current.selection?.exit()
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [selecting])

  // Focus follows the keyboard to tiles rendered after a move, and stays on its tile when the
  // mode changes (the tile is drawn anew and the focus fell to the page). Whatever else has the
  // focus keeps it: a day's "Select all" that Tab reached, sent back to the tile on the next
  // render (the grid scrolling it into view), kept Tab from ever getting past the grid.
  const hadFocus = useRef(false)
  useLayoutEffect(() => {
    const element = container.current
    if (!element) return
    const pending = pendingFocus.current
    const target = pending ?? (hadFocus.current ? active : null)
    if (target === null) return
    const tile = element.querySelector<HTMLElement>(`[data-index="${target}"]`)
    if (!tile) return
    pendingFocus.current = null
    const focused = document.activeElement
    if (focused === tile) return
    const lost = !focused || focused === document.body || !focused.isConnected
    if (pending === null && !lost) return
    tile.focus({ preventScroll: true })
  })
  useEffect(() => {
    const element = container.current
    if (!element) return
    const onIn = () => {
      hadFocus.current = true
    }
    const onOut = (event: FocusEvent) => {
      // Leaving for something outside the grid (not a tile being replaced).
      if (event.relatedTarget instanceof Node && !element.contains(event.relatedTarget)) {
        hadFocus.current = false
      }
    }
    element.addEventListener('focusin', onIn)
    element.addEventListener('focusout', onOut)
    return () => {
      element.removeEventListener('focusin', onIn)
      element.removeEventListener('focusout', onOut)
    }
  }, [sectionNode])

  const selectGroup = useCallback(
    async (i: number, select: boolean) => {
      const section = engine.sections[i]
      if (!section) return
      let items = engine.itemsOf(i)
      if (!items) {
        await loadBlocks(section.first, section.first + section.count - 1)
        items = engine.itemsOf(i)
      }
      if (items) {
        const chosen = items
        latest.current.selection?.update((s) => setMany(s, chosen, select, section.first))
      }
    },
    [engine, loadBlocks],
  )

  const months = useMemo((): MonthMark[] => {
    if (!ready || !dated) return []
    const out: MonthMark[] = []
    engine.sections.forEach((section, i) => {
      const key = section.key.slice(0, 7)
      if (out.at(-1)?.key !== key) out.push({ key, y: engine.positions.top(i) })
    })
    return out
    // The positions change with the engine's version.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ready, dated, version])

  const railShown =
    scrubber && dated && ready && months.length > 1 && engine.height > view.height * 2
  useLayoutEffect(() => {
    // The scrubber takes room beside the grid: lay out at the new width before
    // anything is painted at the old one.
    const element = container.current
    if (element) setWidth(Math.floor(element.clientWidth))
  }, [railShown])

  const jumpTo = useCallback(
    (_month: MonthMark, y: number) => {
      const i = engine.positions.at(y)
      const section = engine.sections[i]
      if (!section) return
      const body = engine.body(i)
      const into = y - engine.bodyTop(i)
      goTo(
        into <= 0 || body <= 0
          ? {
              section: section.key,
              id: null,
              within: 0,
              fraction: -1,
              offset: engine.positions.top(i) - y,
            }
          : { section: section.key, id: null, within: 0, fraction: into / body, offset: 0 },
      )
    },
    [engine, goTo],
  )

  // New placeholders join the light already sweeping (one clock for every part of the band):
  // whenever the placeholders drawn change (`data-sweeps`, set below).
  const aligned = useRef('')
  useLayoutEffect(() => {
    const element = container.current
    const drawn = element?.dataset.sweeps ?? ''
    if (drawn === aligned.current) return
    aligned.current = drawn
    if (drawn) alignSweeps(element ?? null)
  })

  if (!own && buckets.isError && !buckets.data) {
    return (
      <>
        {top}
        <ErrorState
          as="h2"
          title={t("The photos couldn't be loaded")}
          action={
            <Button size="sm" onClick={() => void buckets.refetch()}>
              {t('Try again')}
            </Button>
          }
          details={errorMessage(t, buckets.error)}
        />
      </>
    )
  }
  if (listData?.total === 0) {
    return (
      <>
        {top}
        {empty}
      </>
    )
  }

  const compact = metrics.tiles.kind === 'square'
  const activeSection = ready ? sectionOf(engine.sections, active) : 0
  const focusIndex =
    activeSection >= first && activeSection < last ? active : (engine.sections[first]?.first ?? 0)

  // Placeholders carry their place on the screen, for their part of the light's band.
  const screenTop = Number.isNaN(view.at) ? view.top : view.at
  const sweeps: string[] = []
  const sweepAt = (x: number, y: number) =>
    ({ '--sweep-x': left + Math.round(x), '--sweep-y': Math.round(y - screenTop) }) as CSSProperties

  const drawn = (ready ? engine.sections.slice(first, last) : []).map((section, n) => {
    const i = first + n
    const sectionTop = engine.positions.top(i)
    const bodyTop = engine.bodyTop(i) - sectionTop
    const body = engine.body(i)
    const layout = engine.layoutOf(i)
    const items = engine.itemsOf(i)
    // Nothing of the group has arrived: painted, not built tile by tile.
    const painted = !layout || (!items && !engine.anyLoaded(i))
    const rows: ReactNode[] = []
    if (layout && !painted) {
      const from = renderTop - sectionTop - bodyTop
      const to = renderBottom - sectionTop - bodyTop
      for (const row of layout.rows) {
        if (row.top + row.height < from) continue
        if (row.top > to) break
        const cells = row.x.map(
          (_, k) => items?.[row.start + k] ?? engine.itemAt(section.first + row.start + k),
        )
        // A row still waiting for all its items takes the light as one; otherwise each gap does.
        const waiting = cells.every((cell) => !cell)
        if (waiting) sweeps.push(`${section.key}/${row.start}`)
        else if (cells.some((cell) => !cell)) sweeps.push(`${section.key}/${row.start}~`)
        const rowY = engine.bodyTop(i) + row.top
        const reach = (row.x.at(-1) ?? 0) + (row.width.at(-1) ?? 0)
        rows.push(
          <div
            key={row.start}
            className={cn('absolute inset-x-0', waiting && 'sweep')}
            style={{
              top: row.top,
              height: row.height,
              ...(waiting
                ? {
                    ...sweepAt(0, rowY),
                    clipPath:
                      reach < metrics.width ? `inset(0 ${metrics.width - reach}px 0 0)` : undefined,
                  }
                : null),
            }}
          >
            {row.x.map((x, k) => {
              const within = row.start + k
              const index = section.first + within
              const item = cells[k]
              const w = row.width[k] ?? 0
              if (!item) {
                return (
                  <span
                    key={within}
                    aria-hidden="true"
                    className={cn('absolute top-0 bg-muted', !waiting && 'sweep')}
                    style={{
                      left: x,
                      width: w,
                      height: row.height,
                      ...(waiting ? null : sweepAt(x, rowY)),
                    }}
                  />
                )
              }
              return (
                <Tile
                  key={item.id}
                  item={item}
                  index={index}
                  href={itemHref ? itemHref(item) : viewerHref(item.id, source)}
                  label={tileName(item)}
                  x={x}
                  width={w}
                  height={row.height}
                  selecting={selecting}
                  selected={!!selection?.items.has(item.id)}
                  focusable={index === focusIndex}
                  images={engine.showImage(item.id, !fast)}
                  compact={compact}
                  corner={corner ? corner(item) : null}
                />
              )
            })}
          </div>,
        )
      }
    }
    if (painted) sweeps.push(section.key)
    const groupItems = items ?? noItems
    return (
      <div
        key={section.key}
        className="absolute inset-x-0"
        style={{ top: sectionTop, height: engine.positions.height(i) }}
      >
        {engine.hasBanner(i) ? (
          <MonthBanner
            month={section.key.slice(0, 7)}
            count={engine.monthCount(i)}
            height={metrics.banner ?? 0}
            compact={compact}
            language={language}
          />
        ) : null}
        {heading === 'none' ? null : (
          <SectionHeader
            kind={heading === 'month' ? 'month' : 'day'}
            inMonth={!!metrics.banner}
            group={section.key}
            count={section.count}
            place={placeText(engine.placeOf(i), 'short', language)}
            custom={header ? header(section.key, groupItems) : null}
            name={groupNames.get(section.key)}
            selecting={selecting}
            selectable={!!selection}
            chosen={
              selection && selecting
                ? groupItems.filter((it) => selection.items.has(it.id)).length
                : 0
            }
            compact={compact}
            language={language}
            onSelect={(select) => void selectGroup(i, select)}
          />
        )}
        <div
          className={cn('absolute inset-x-0', painted && 'sweep')}
          style={{
            top: bodyTop,
            height: body,
            ...(painted
              ? {
                  ...placeholderStyle(
                    placeholderShape(metrics, section.count, body, engine.averageAspect),
                    metrics.width,
                  ),
                  ...sweepAt(0, engine.bodyTop(i)),
                }
              : null),
          }}
        >
          {rows}
        </div>
      </div>
    )
  })

  const rail = railShown ? (
    <Scrubber
      variant={desktop ? 'rail' : 'handle'}
      months={months}
      total={engine.height}
      view={viewNow}
      onJump={jumpTo}
      language={language}
    />
  ) : null

  return (
    <div className="flex items-start gap-4">
      <div className="min-w-0 flex-1">
        {top}
        <section
          ref={sectionRef}
          aria-label={label}
          aria-busy={!ready || fetching > 0 || inView.some((block) => !engine.block(block))}
          data-keep-scroll={restore ? '' : undefined}
          data-fast={fast ? '' : undefined}
          data-sweeps={fast ? undefined : sweeps.join(' ') || undefined}
          className="relative touch-pan-y [overflow-anchor:none]"
          style={{ height: ready ? engine.height : view.height }}
        >
          {ready ? (
            drawn
          ) : (
            // Until the list's shape is known: the boot frame's sheet, at this grid's size.
            <BootSheet
              month={monthHeadings && !header && heading === 'day'}
              day={heading !== 'none'}
              row={rowTargets[gridSize]}
              columns={phoneColumns[gridSize]}
              className={cn(
                'absolute inset-y-0 left-0',
                // Beside where the date rail will be.
                desktop && scrubber && dated ? 'right-[88px]' : 'right-0',
              )}
            />
          )}
        </section>
      </div>
      {rail}
    </div>
  )
}

const noItems: AssetSummary[] = []
