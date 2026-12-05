/**
 * The grid's engine: from a list's buckets and the blocks of items that have
 * arrived, where every group and row is, and which item to keep in place
 * when heights change. Groups that have not loaded are estimated from their
 * counts; once a group's items arrive its rows are laid out and its true
 * height replaces the estimate, and the grid scrolls by the difference so
 * the item on screen stays where it was.
 */
import type { AssetSummary, Bucket, PlaceName } from '@/api/types'

import type { BlockData } from './data'
import { aspectOf, justify, rowAt, rowOf, squareGrid, type GroupLayout } from './layout'
import type { Anchor } from './memory'
import {
  blocksBetween,
  buildBlocks,
  buildSections,
  estimateBody,
  Positions,
  sectionOf,
  type Block,
  type Heading,
  type Metrics,
  type Section,
} from './model'

export interface EngineInput {
  buckets: readonly Bucket[]
  dated: boolean
  /** Each bucket is fetched on its own (groups that need not follow one another). */
  apart?: boolean
  heading: Heading
  metrics: Metrics
}

/** What the engine keeps between visits of a list. */
export interface EngineMemory {
  heights: Map<string, number>
  average: number | null
}

const defaultAspect = 1.25

export class GridEngine {
  sections: Section[] = []
  blocks: Block[] = []
  positions = new Positions([])
  /** Bumped whenever a height changes, or a group's rows replace its estimate. */
  version = 0

  private input: EngineInput | null = null
  private signature = ''
  private bodies: number[] = []
  private index = new Map<string, number>()
  private layouts = new Map<string, GroupLayout>()
  private items = new Map<string, AssetSummary[]>()
  private readonly memory: EngineMemory
  private readonly lookup: (block: Block) => BlockData | undefined
  private shown = new Set<string>()

  constructor(memory: EngineMemory, lookup: (block: Block) => BlockData | undefined) {
    this.memory = memory
    this.lookup = lookup
  }

  get total(): number {
    return this.sections.length
      ? (this.sections.at(-1)?.first ?? 0) + (this.sections.at(-1)?.count ?? 0)
      : 0
  }

  get height(): number {
    return this.positions.total
  }

  get heading(): Heading {
    return this.input?.heading ?? 'day'
  }

  get metrics(): Metrics | null {
    return this.input?.metrics ?? null
  }

  /** Takes the list's buckets and the layout's sizes; true when anything moved. */
  configure(input: EngineInput): boolean {
    const previous = this.input
    const sameList =
      previous?.buckets === input.buckets &&
      previous.dated === input.dated &&
      previous.apart === input.apart
    if (
      sameList &&
      previous.heading === input.heading &&
      sameMetrics(previous.metrics, input.metrics)
    ) {
      return false
    }
    this.input = input
    if (!sameList) {
      this.blocks = buildBlocks(input.buckets, input.dated, input.apart)
      this.items.clear()
    }
    this.sections = buildSections(input.buckets, input.heading)
    this.index = new Map(this.sections.map((s, i) => [s.key, i]))
    const t = input.metrics.tiles
    this.signature = `${input.metrics.width}|${t.kind}|${t.kind === 'square' ? t.columns : t.target}|${t.gap}|${input.heading}|${input.metrics.banner ?? 0}`
    this.layouts.clear()
    this.measureAll()
    return true
  }

  private memoryKey(section: Section): string {
    return `${this.signature}|${section.key}:${section.count}`
  }

  private bodyOf(i: number): number {
    const section = this.sections[i]
    const metrics = this.input?.metrics
    if (!section || !metrics) return 0
    const layout = this.layouts.get(section.key)
    if (layout) return layout.height
    if (metrics.tiles.kind === 'square') return estimateBody(section.count, metrics, 1)
    return (
      this.memory.heights.get(this.memoryKey(section)) ??
      estimateBody(section.count, metrics, this.memory.average ?? defaultAspect)
    )
  }

  /** Whether group `i` starts a month and carries the month's large heading. */
  hasBanner(i: number): boolean {
    if (this.heading !== 'day' || !this.input?.metrics.banner) return false
    const key = this.sections[i]?.key
    if (!key) return false
    return i === 0 || this.sections[i - 1]?.key.slice(0, 7) !== key.slice(0, 7)
  }

  /** How many items the month of group `i` has (for its large heading). */
  monthCount(i: number): number {
    const month = this.sections[i]?.key.slice(0, 7)
    let count = 0
    for (let j = i; j < this.sections.length; j += 1) {
      const section = this.sections[j]
      if (!section || section.key.slice(0, 7) !== month) break
      count += section.count
    }
    return count
  }

  /** The height above group `i`'s tiles: its heading, and the month's when it starts one. */
  headerHeight(i: number): number {
    if (this.heading === 'none') return 0
    const metrics = this.input?.metrics
    return (metrics?.header ?? 0) + (this.hasBanner(i) ? (metrics?.banner ?? 0) : 0)
  }

  private measureAll(): void {
    this.bodies = this.sections.map((_, i) => this.bodyOf(i))
    this.place()
  }

  private place(): void {
    const spacing = this.input?.metrics.spacing ?? 0
    const n = this.sections.length
    this.positions = new Positions(
      this.bodies.map((body, i) => this.headerHeight(i) + body + (i < n - 1 ? spacing : 0)),
    )
    this.version += 1
  }

  /** The top of a group's tiles. */
  bodyTop(i: number): number {
    return this.positions.top(i) + this.headerHeight(i)
  }

  body(i: number): number {
    return this.bodies[i] ?? 0
  }

  sectionIndex(key: string): number | undefined {
    return this.index.get(key)
  }

  /** The cached items of a block, if they arrived. */
  block(block: Block): BlockData | undefined {
    return this.lookup(block)
  }

  /** The item at an absolute index, if its block has arrived. */
  itemAt(index: number): AssetSummary | undefined {
    const [block] = blocksBetween(this.blocks, index, index)
    if (!block) return undefined
    return this.lookup(block)?.items[index - block.first]
  }

  /** Whether any of group `i`'s items has arrived (a group can span blocks). */
  anyLoaded(i: number): boolean {
    const section = this.sections[i]
    if (!section) return false
    return blocksBetween(this.blocks, section.first, section.first + section.count - 1).some(
      (block) => this.lookup(block) !== undefined,
    )
  }

  /** The average shape of the list's items, as estimates use it. */
  get averageAspect(): number {
    return this.memory.average ?? defaultAspect
  }

  /** A group's items, when every one of them has arrived. */
  itemsOf(i: number): AssetSummary[] | null {
    const section = this.sections[i]
    if (!section) return null
    const known = this.items.get(section.key)
    if (known) return known
    const end = section.first + section.count
    const out: AssetSummary[] = []
    for (const block of blocksBetween(this.blocks, section.first, end - 1)) {
      const data = this.lookup(block)
      if (!data) return null
      const from = Math.max(0, section.first - block.first)
      const to = Math.min(block.count, end - block.first)
      if (data.items.length < to) return null
      for (let k = from; k < to; k += 1) {
        const item = data.items[k]
        if (item) out.push(item)
      }
    }
    if (out.length !== section.count) return null
    this.items.set(section.key, out)
    return out
  }

  /** A group's rows: from its items (justified), or from its count (square cells). */
  layoutOf(i: number): GroupLayout | null {
    const section = this.sections[i]
    const metrics = this.input?.metrics
    if (!section || !metrics) return null
    const known = this.layouts.get(section.key)
    if (known) return known
    let layout: GroupLayout
    if (metrics.tiles.kind === 'square') {
      layout = squareGrid(section.count, { ...metrics.tiles, width: metrics.width })
    } else {
      const items = this.itemsOf(i)
      if (!items) return null
      layout = justify(
        items.map((item) => aspectOf(item.width, item.height)),
        { ...metrics.tiles, width: metrics.width },
      )
      this.memory.heights.set(this.memoryKey(section), layout.height)
    }
    this.layouts.set(section.key, layout)
    // Its items now sit in rows rather than at estimated heights within it,
    // even when the group's height was known (remembered): an anchor in it moves.
    this.version += 1
    return layout
  }

  /**
   * Lays out the groups whose items have arrived among `blocks`; true when
   * anything moved (a height, or a group's rows). The first items to arrive
   * set the average aspect ratio the estimates use.
   */
  ingest(blocks: readonly Block[]): boolean {
    if (!this.input || this.input.metrics.tiles.kind === 'square') return false
    const version = this.version
    if (this.memory.average === null) {
      const sample = blocks.map((b) => this.lookup(b)).find((d) => d && d.items.length >= 20)
      if (sample) {
        const sum = sample.items.reduce((s, item) => s + aspectOf(item.width, item.height), 0)
        this.memory.average = sum / sample.items.length
        this.measureAll()
      }
    }
    let changed = false
    for (const block of blocks) {
      if (!this.lookup(block)) continue
      const from = sectionOf(this.sections, block.first)
      const to = sectionOf(this.sections, block.first + block.count - 1)
      for (let i = from; i <= to; i += 1) {
        // A group drawn before its block came this way has rows but its estimated height.
        const layout = this.layoutOf(i)
        if (layout && layout.height !== this.bodies[i]) {
          this.bodies[i] = layout.height
          changed = true
        }
      }
    }
    if (changed) this.place()
    return this.version !== version
  }

  /** The point a window top at `viewTop` (grid coordinates) shows, to keep in place. */
  anchorAt(viewTop: number): Anchor | null {
    const first = this.sections[0]
    if (!first) return null
    if (viewTop <= 0) {
      return { section: first.key, id: null, within: 0, fraction: -1, offset: -viewTop }
    }
    const i = this.positions.at(viewTop)
    const section = this.sections[i]
    if (!section) return null
    const bodyTop = this.bodyTop(i)
    if (viewTop < bodyTop) {
      return {
        section: section.key,
        id: null,
        within: 0,
        fraction: -1,
        offset: this.positions.top(i) - viewTop,
      }
    }
    const layout = this.layouts.get(section.key)
    const items = this.items.get(section.key)
    if (layout && items) {
      const r = Math.min(layout.rows.length - 1, rowAt(layout, viewTop - bodyTop))
      const row = layout.rows[r]
      if (row) {
        return {
          section: section.key,
          id: items[row.start]?.id ?? null,
          within: row.start,
          fraction: 0,
          offset: bodyTop + row.top - viewTop,
        }
      }
    }
    const body = this.body(i)
    return {
      section: section.key,
      id: null,
      within: 0,
      fraction: body > 0 ? Math.min(1, (viewTop - bodyTop) / body) : 0,
      offset: 0,
    }
  }

  /** Whether an anchor's point is exact now: its item's group is laid out (or it names no item). */
  settles(anchor: Anchor): boolean {
    if (anchor.id === null) return true
    const i = this.index.get(anchor.section)
    if (i === undefined) return true
    const key = this.sections[i]?.key ?? ''
    return this.layouts.has(key) && this.items.has(key)
  }

  /** Where an anchor's point is now (grid coordinates), or null when its group is gone. */
  anchorY(anchor: Anchor): number | null {
    let i = this.index.get(anchor.section)
    if (i === undefined) {
      // The group went away (its items were removed): the next older one.
      const next = this.sections.findIndex((s) => s.key < anchor.section)
      if (next < 0) return null
      i = next
      return this.positions.top(i)
    }
    if (anchor.fraction < 0) return this.positions.top(i)
    const bodyTop = this.bodyTop(i)
    if (anchor.id === null) return bodyTop + anchor.fraction * this.body(i)
    const layout = this.layouts.get(this.sections[i]?.key ?? '')
    const items = this.items.get(this.sections[i]?.key ?? '')
    if (layout && items) {
      let within =
        items[anchor.within]?.id === anchor.id
          ? anchor.within
          : items.findIndex((it) => it.id === anchor.id)
      if (within < 0) within = Math.min(anchor.within, items.length - 1)
      const row = layout.rows[rowOf(layout, within)]
      return bodyTop + (row?.top ?? 0)
    }
    const count = this.sections[i]?.count ?? 1
    return bodyTop + (anchor.within / Math.max(1, count)) * this.body(i)
  }

  /**
   * Whether a tile shows its thumbnail: always when allowed (not flinging),
   * and still, while flinging, for a tile that showed it before.
   */
  showImage(id: string, allowed: boolean): boolean {
    if (!allowed) return this.shown.has(id)
    if (this.shown.size > 4000) this.shown.clear()
    this.shown.add(id)
    return true
  }

  /** Where a day group's photos were taken, when the list says (day buckets only). */
  placeOf(i: number): PlaceName | null {
    const section = this.sections[i]
    if (!section || this.heading !== 'day') return null
    return this.input?.buckets[section.buckets[0]]?.placeName ?? null
  }

  /**
   * Forgets the items and rows of groups far from `[from, to)`, keeping
   * their heights, so a long session does not hold every item it saw.
   */
  prune(from: number, to: number): void {
    if (this.items.size < 400) return
    for (const key of [...this.items.keys()]) {
      const i = this.index.get(key)
      if (i === undefined || i < from - 150 || i >= to + 150) {
        this.items.delete(key)
        if (this.input?.metrics.tiles.kind !== 'square') this.layouts.delete(key)
      }
    }
  }

  /** The grid position of an item (its row's top), when its group is laid out. */
  itemY(index: number): { top: number; height: number } | null {
    const i = sectionOf(this.sections, index)
    const section = this.sections[i]
    if (!section || index < section.first || index >= section.first + section.count) return null
    const layout = this.layoutOf(i)
    if (!layout) return null
    const row = layout.rows[rowOf(layout, index - section.first)]
    if (!row) return null
    return { top: this.bodyTop(i) + row.top, height: row.height }
  }
}

function sameMetrics(a: Metrics, b: Metrics): boolean {
  if (a.width !== b.width || a.header !== b.header || a.spacing !== b.spacing) return false
  if ((a.banner ?? 0) !== (b.banner ?? 0)) return false
  const x = a.tiles
  const y = b.tiles
  if (x.kind !== y.kind || x.gap !== y.gap) return false
  if (x.kind === 'square' && y.kind === 'square') return x.columns === y.columns
  if (x.kind === 'justified' && y.kind === 'justified') return x.target === y.target
  return false
}
