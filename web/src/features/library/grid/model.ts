/**
 * The grid's model of a list before and while its items load: groups
 * (sections) made from the bucket counts, the blocks the items are fetched
 * in, and the heights that place every group on the page. Positions are
 * absolute item indexes (0 is the newest), so a loaded page lands where its
 * bucket counts say it does.
 */
import type { Bucket } from '@/api/types'

import { estimateJustified, squareHeight } from './layout'
import type { GridSize } from './memory'

/** Grid sizes in order, smallest tiles first (pinching out moves along it). */
export const gridSizes: readonly GridSize[] = ['small', 'medium', 'large']

/** Row heights on desktops and columns on phones, by tile size. */
export const rowTargets: Record<GridSize, number> = { small: 120, medium: 172, large: 240 }
export const phoneColumns: Record<GridSize, number> = { small: 5, medium: 4, large: 3 }

/** How groups are headed: by day, by month (zoomed out), or not at all (an album in its order). */
export type Heading = 'day' | 'month' | 'none'

/** A group of the grid: a day, a month, or a run of an ungrouped list. */
export interface Section {
  /** `YYYY-MM-DD`, `YYYY-MM`, or `#<n>` for a run of an ungrouped list. */
  key: string
  /** Absolute index of the group's first item. */
  first: number
  count: number
  /** The buckets it covers, `[from, to)`. */
  buckets: [number, number]
}

/** Items fetched together: whole buckets, or a run of an ungrouped list. */
export interface Block {
  key: string
  first: number
  count: number
  /** Lists the block from its first item (`after`); null when it follows the previous block's last page. */
  after: string | null
  /** Lists the items just before the block's end (`before`), when known. */
  before: string | null
}

/** Most items one request asks for (the contract's `limit` is at most 500). */
export const pageLimit = 500
/** Blocks gather small buckets up to about this many items. */
export const blockTarget = 240
/** An ungrouped list is laid out and fetched in runs of this many items. */
export const runLength = 300

/** Absolute index of each bucket's first item, and one past the end. */
export function bucketOffsets(buckets: readonly Bucket[]): Int32Array {
  const out = new Int32Array(buckets.length + 1)
  let total = 0
  buckets.forEach((bucket, i) => {
    out[i] = total
    total += bucket.count
  })
  out[buckets.length] = total
  return out
}

/** The groups of a list: one per day, per month (several day buckets), or runs of an ungrouped list. */
export function buildSections(buckets: readonly Bucket[], heading: Heading): Section[] {
  const offsets = bucketOffsets(buckets)
  const sections: Section[] = []
  if (heading === 'none') {
    const total = offsets[buckets.length] ?? 0
    for (let first = 0, n = 0; first < total; first += runLength, n += 1) {
      sections.push({
        key: `#${n}`,
        first,
        count: Math.min(runLength, total - first),
        buckets: [0, buckets.length],
      })
    }
    return sections
  }
  buckets.forEach((bucket, i) => {
    const key = heading === 'month' ? bucket.key.slice(0, 7) : bucket.key
    const last = sections.at(-1)
    if (last?.key === key) {
      last.count += bucket.count
      last.buckets[1] = i + 1
    } else sections.push({ key, first: offsets[i] ?? 0, count: bucket.count, buckets: [i, i + 1] })
  })
  return sections
}

/**
 * The blocks a list is fetched in. Dated lists gather whole buckets (a day
 * bucket starts a block with `after=<its start>`; the next bucket's start
 * ends it with `before`), so any block loads on its own. An ungrouped list
 * (one bucket) is fetched in runs, each after the previous one's last page.
 * Groups that need not follow one another in the list (`apart`: a shared
 * album's batches, or some of them) are each a block of their own, listed
 * from their start only.
 */
export function buildBlocks(buckets: readonly Bucket[], dated: boolean, apart = false): Block[] {
  const offsets = bucketOffsets(buckets)
  const blocks: Block[] = []
  if (apart) {
    buckets.forEach((bucket, i) => {
      blocks.push({
        key: `${bucket.key}:${bucket.count}`,
        first: offsets[i] ?? 0,
        count: bucket.count,
        after: bucket.start,
        before: null,
      })
    })
    return blocks
  }
  if (!dated) {
    const total = offsets[buckets.length] ?? 0
    for (let first = 0, n = 0; first < total; first += runLength, n += 1) {
      blocks.push({
        key: `#${n}/${total}`,
        first,
        count: Math.min(runLength, total - first),
        after: n === 0 ? (buckets[0]?.start ?? '') : null,
        before: null,
      })
    }
    return blocks
  }
  let i = 0
  while (i < buckets.length) {
    const from = i
    let count = buckets[i]?.count ?? 0
    i += 1
    // Gather small buckets; a big one stays alone.
    while (i < buckets.length && count < blockTarget) {
      const next = buckets[i]?.count ?? 0
      if (count + next > pageLimit) break
      count += next
      i += 1
    }
    const head = buckets[from]
    if (!head) break
    blocks.push({
      key: `${head.key}+${i - from}:${count}`,
      first: offsets[from] ?? 0,
      count,
      after: head.start,
      before: buckets[i]?.start ?? null,
    })
  }
  return blocks
}

/** The blocks holding items `[first, last]` (binary search on block starts). */
export function blocksBetween(blocks: readonly Block[], first: number, last: number): Block[] {
  let lo = 0
  let hi = blocks.length - 1
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1
    if ((blocks[mid]?.first ?? 0) <= first) lo = mid
    else hi = mid - 1
  }
  const out: Block[] = []
  for (let i = lo; i < blocks.length; i += 1) {
    const block = blocks[i]
    if (!block || block.first > last) break
    if (block.first + block.count > first) out.push(block)
  }
  return out
}

/** The block before `block` in the list, for a run that follows its last page. */
export function blockBefore(blocks: readonly Block[], block: Block): Block | null {
  const i = blocks.indexOf(block)
  return i > 0 ? (blocks[i - 1] ?? null) : null
}

/** How the grid lays out: justified rows or a square grid, with its header and spacing sizes. */
export interface Metrics {
  width: number
  tiles:
    | { kind: 'justified'; target: number; gap: number }
    | { kind: 'square'; columns: number; gap: number }
  /** A group's heading and the space under it (0 without headings). */
  header: number
  /**
   * The month's large heading above the first day of each month (the
   * timeline), 0 for none. Only with day headings.
   */
  banner?: number
  /** Space after each group but the last. */
  spacing: number
}

/** The height of a group's tiles before its items load. */
export function estimateBody(count: number, metrics: Metrics, averageAspect: number): number {
  const tiles = metrics.tiles
  if (tiles.kind === 'square') return squareHeight(count, { ...tiles, width: metrics.width })
  return estimateJustified(count, averageAspect, { ...tiles, width: metrics.width })
}

/** Prefix sums of group heights, with lookups both ways. */
export class Positions {
  /** Top of each group, and the total height at the end. */
  readonly tops: Float64Array

  constructor(heights: ArrayLike<number>) {
    this.tops = new Float64Array(heights.length + 1)
    let y = 0
    for (let i = 0; i < heights.length; i += 1) {
      this.tops[i] = y
      y += heights[i] ?? 0
    }
    this.tops[heights.length] = y
  }

  get total(): number {
    return this.tops[this.tops.length - 1] ?? 0
  }

  top(i: number): number {
    return this.tops[i] ?? this.total
  }

  height(i: number): number {
    return (this.tops[i + 1] ?? this.total) - (this.tops[i] ?? this.total)
  }

  /** The group at height `y` (the last one for anything past the end). */
  at(y: number): number {
    const n = this.tops.length - 1
    if (n <= 0) return 0
    let lo = 0
    let hi = n - 1
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1
      if ((this.tops[mid] ?? 0) <= y) lo = mid
      else hi = mid - 1
    }
    return lo
  }

  /** Groups `[from, to)` that overlap heights `[top, bottom)`. */
  between(top: number, bottom: number): [number, number] {
    const n = this.tops.length - 1
    if (n <= 0 || bottom <= top) return [0, 0]
    const from = this.at(Math.max(0, top))
    let to = from
    while (to < n && (this.tops[to] ?? 0) < bottom) to += 1
    return [from, Math.max(from + 1, to)]
  }
}

/** The group holding item `index` (binary search on group starts). */
export function sectionOf(sections: readonly Section[], index: number): number {
  let lo = 0
  let hi = sections.length - 1
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1
    if ((sections[mid]?.first ?? 0) <= index) lo = mid
    else hi = mid - 1
  }
  return lo
}

/** A month on the scrubber: where its first group starts. */
export interface MonthMark {
  /** `YYYY-MM`. */
  key: string
  /** Top of the month's first group, in grid coordinates. */
  y: number
}

/** The month at grid height `y` (the last month that starts at or above it). */
export function monthAt(months: readonly MonthMark[], y: number): number {
  let lo = 0
  let hi = months.length - 1
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1
    if ((months[mid]?.y ?? 0) <= y + 1) lo = mid
    else hi = mid - 1
  }
  return Math.max(0, lo)
}
