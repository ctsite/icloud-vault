import { describe, expect, it } from 'vitest'

import type { AssetSummary, Bucket } from '@/api/types'

import type { BlockData } from './data'
import { GridEngine } from './engine'
import {
  blocksBetween,
  bucketOffsets,
  buildBlocks,
  buildSections,
  monthAt,
  Positions,
  sectionOf,
  type Block,
  type Metrics,
} from './model'

const bucket = (key: string, count: number): Bucket => ({ key, count, start: `start:${key}` })

const days = [
  bucket('2026-11-23', 9),
  bucket('2026-11-22', 7),
  bucket('2026-11-02', 300),
  bucket('2026-10-30', 120),
  bucket('2026-10-01', 800),
  bucket('2026-09-15', 4),
]

describe('groups and blocks from bucket counts', () => {
  it('place every bucket at its first index', () => {
    expect([...bucketOffsets(days)]).toEqual([0, 9, 16, 316, 436, 1236, 1240])
  })

  it('make a group per day, or per month when zoomed out', () => {
    const byDay = buildSections(days, 'day')
    expect(byDay.map((s) => [s.key, s.first, s.count])).toEqual([
      ['2026-11-23', 0, 9],
      ['2026-11-22', 9, 7],
      ['2026-11-02', 16, 300],
      ['2026-10-30', 316, 120],
      ['2026-10-01', 436, 800],
      ['2026-09-15', 1236, 4],
    ])
    const byMonth = buildSections(days, 'month')
    expect(byMonth.map((s) => [s.key, s.first, s.count, s.buckets])).toEqual([
      ['2026-11', 0, 316, [0, 3]],
      ['2026-10', 316, 920, [3, 5]],
      ['2026-09', 1236, 4, [5, 6]],
    ])
  })

  it('cut an ungrouped list into runs', () => {
    const runs = buildSections([bucket('', 700)], 'none')
    expect(runs.map((s) => [s.key, s.first, s.count])).toEqual([
      ['#0', 0, 300],
      ['#1', 300, 300],
      ['#2', 600, 100],
    ])
  })

  it('fetch small days together, a big day alone, each from its own start', () => {
    const blocks = buildBlocks(days, true)
    expect(blocks.map((b) => [b.first, b.count, b.after, b.before])).toEqual([
      [0, 316, 'start:2026-11-23', 'start:2026-10-30'],
      [316, 120, 'start:2026-10-30', 'start:2026-10-01'],
      [436, 800, 'start:2026-10-01', 'start:2026-09-15'],
      [1236, 4, 'start:2026-09-15', null],
    ])
    // Every item is in exactly one block.
    let next = 0
    for (const block of blocks) {
      expect(block.first).toBe(next)
      next += block.count
    }
    expect(next).toBe(1240)
  })

  it('fetch an ungrouped list in runs, each after the one before', () => {
    const blocks = buildBlocks([bucket('', 650)], false)
    expect(blocks.map((b) => [b.first, b.count, b.after])).toEqual([
      [0, 300, 'start:'],
      [300, 300, null],
      [600, 50, null],
    ])
  })

  it('fetch groups apart each from its own start only (a shared album’s batches)', () => {
    const batches = [bucket('b0', 6), bucket('b2', 72), bucket('b4', 640)]
    const blocks = buildBlocks(batches, true, true)
    expect(blocks.map((b) => [b.key, b.first, b.count, b.after, b.before])).toEqual([
      ['b0:6', 0, 6, 'start:b0', null],
      ['b2:72', 6, 72, 'start:b2', null],
      ['b4:640', 78, 640, 'start:b4', null],
    ])
  })

  it('find the blocks and the group holding a range of items', () => {
    const blocks = buildBlocks(days, true)
    expect(blocksBetween(blocks, 0, 0).map((b) => b.first)).toEqual([0])
    expect(blocksBetween(blocks, 300, 440).map((b) => b.first)).toEqual([0, 316, 436])
    expect(blocksBetween(blocks, 1239, 1239).map((b) => b.first)).toEqual([1236])
    const sections = buildSections(days, 'day')
    expect(sectionOf(sections, 0)).toBe(0)
    expect(sectionOf(sections, 15)).toBe(1)
    expect(sectionOf(sections, 1237)).toBe(5)
  })
})

describe('positions', () => {
  const positions = new Positions([100, 50, 200, 10])

  it('add heights up', () => {
    expect([...positions.tops]).toEqual([0, 100, 150, 350, 360])
    expect(positions.total).toBe(360)
    expect(positions.height(2)).toBe(200)
  })

  it('find the group at a height, and the groups in a window', () => {
    expect(positions.at(0)).toBe(0)
    expect(positions.at(99)).toBe(0)
    expect(positions.at(100)).toBe(1)
    expect(positions.at(10_000)).toBe(3)
    expect(positions.between(120, 160)).toEqual([1, 3])
    expect(positions.between(0, 360)).toEqual([0, 4])
    expect(positions.between(355, 900)).toEqual([3, 4])
  })

  it('find the month at a height', () => {
    const months = [
      { key: '2026-11', y: 0 },
      { key: '2026-10', y: 500 },
      { key: '2026-09', y: 900 },
    ]
    expect(monthAt(months, 0)).toBe(0)
    expect(monthAt(months, 499)).toBe(1)
    expect(monthAt(months, 700)).toBe(1)
    expect(monthAt(months, 5000)).toBe(2)
  })
})

function item(id: string, width: number, height: number): AssetSummary {
  return {
    id,
    accountId: 'a',
    localTime: '2026-11-23T12:00:00',
    day: '2026-11-23',
    kind: 'photo',
    flags: [],
    favorite: false,
    area: 'library',
    inIcloud: true,
    width,
    height,
    durationMs: null,
    thumb: null,
    color: '#888888',
  }
}

const metrics: Metrics = {
  width: 1000,
  tiles: { kind: 'justified', target: 200, gap: 4 },
  header: 44,
  spacing: 24,
}

/** An engine over `days`, with blocks that "arrive" when put into `loaded`. */
function engineWith(loaded: Map<string, BlockData>) {
  const engine = new GridEngine({ heights: new Map(), average: null }, (block: Block) =>
    loaded.get(block.key),
  )
  engine.configure({ buckets: days, dated: true, heading: 'day', metrics })
  const arrive = (block: Block, shape: (n: number) => [number, number]) => {
    loaded.set(block.key, {
      items: Array.from({ length: block.count }, (_, n) => item(`${block.key}/${n}`, ...shape(n))),
      next: null,
    })
  }
  return { engine, arrive }
}

describe('the engine', () => {
  it('estimates every group from its count before anything loads', () => {
    const { engine } = engineWith(new Map())
    expect(engine.sections).toHaveLength(6)
    expect(engine.total).toBe(1240)
    expect(engine.height).toBeGreaterThan(0)
    // An estimate grows with the count.
    expect(engine.body(4)).toBeGreaterThan(engine.body(3))
    expect(engine.layoutOf(0)).toBeNull()
  })

  it('replaces a group’s estimate with its rows when its items arrive', () => {
    const loaded = new Map<string, BlockData>()
    const { engine, arrive } = engineWith(loaded)
    const before = engine.height
    const block = engine.blocks[1]
    if (!block) throw new Error('a second block')
    // Tall portraits: more rows than the estimate expected.
    arrive(block, () => [3000, 4000])
    expect(engine.ingest([block])).toBe(true)
    const layout = engine.layoutOf(3)
    expect(layout).not.toBeNull()
    expect(engine.body(3)).toBe(layout?.height)
    expect(engine.height).not.toBe(before)
  })

  it('keeps the anchored item where it was when a group above it is corrected', () => {
    const loaded = new Map<string, BlockData>()
    const { engine, arrive } = engineWith(loaded)
    const [first, second] = engine.blocks
    if (!first || !second) throw new Error('two blocks')
    // The window shows the group of 30 October, already laid out.
    arrive(second, (n) => (n % 2 ? [4000, 3000] : [3000, 4000]))
    engine.ingest([second])
    const viewTop = engine.bodyTop(3) + 300
    const anchor = engine.anchorAt(viewTop)
    expect(anchor?.id).not.toBeNull()
    if (!anchor) throw new Error('an anchor')
    const screenBefore = (engine.anchorY(anchor) ?? 0) - viewTop
    expect(screenBefore).toBe(anchor.offset)
    // The groups above arrive, with other heights than estimated.
    arrive(first, () => [1000, 1000])
    const heightAbove = engine.positions.top(3)
    expect(engine.ingest([first])).toBe(true)
    const moved = engine.positions.top(3) - heightAbove
    expect(moved).not.toBe(0)
    // Scrolling by what changed above puts the anchored item back on the same spot.
    const newViewTop = viewTop + moved
    expect((engine.anchorY(anchor) ?? 0) - newViewTop).toBe(screenBefore)
  })

  it('remembers a laid-out group’s height for the next visit, items or not', () => {
    const loaded = new Map<string, BlockData>()
    const memory = { heights: new Map<string, number>(), average: null }
    const engine = new GridEngine(memory, (block: Block) => loaded.get(block.key))
    engine.configure({ buckets: days, dated: true, heading: 'day', metrics })
    const block = engine.blocks[1]
    if (!block) throw new Error('a block')
    loaded.set(block.key, {
      items: Array.from({ length: block.count }, (_, n) => item(String(n), 3000, 4000)),
      next: null,
    })
    engine.ingest([block])
    const exact = engine.body(3)
    loaded.clear()
    const again = new GridEngine(memory, (b: Block) => loaded.get(b.key))
    again.configure({ buckets: days, dated: true, heading: 'day', metrics })
    expect(again.body(3)).toBe(exact)
  })

  it('moves an anchor to its row when its group’s items arrive, even at a remembered height', () => {
    const loaded = new Map<string, BlockData>()
    const memory = { heights: new Map<string, number>(), average: null }
    const shape = (n: number): [number, number] => (n % 3 ? [4000, 3000] : [3000, 4000])
    const fill = (block: Block) =>
      loaded.set(block.key, {
        items: Array.from({ length: block.count }, (_, n) =>
          item(`${block.key}/${n}`, ...shape(n)),
        ),
        next: null,
      })
    // A first visit lays the group of 30 October out, and remembers its height.
    const first = new GridEngine(memory, (b: Block) => loaded.get(b.key))
    first.configure({ buckets: days, dated: true, heading: 'day', metrics })
    const block = first.blocks[1]
    const section = first.sections[3]
    if (!block || !section) throw new Error('a block')
    fill(block)
    first.ingest([block])
    const row = first.layoutOf(3)?.rows[5]
    if (!row) throw new Error('a row')
    const anchor = {
      section: section.key,
      id: `${block.key}/${String(section.first - block.first + row.start)}`,
      within: row.start,
      fraction: 0,
      offset: -40,
    }
    const exact = first.bodyTop(3) + row.top
    expect(first.anchorY(anchor)).toBe(exact)
    // Coming back: the height is known, the items not yet; the anchor is an estimate within it.
    loaded.clear()
    const again = new GridEngine(memory, (b: Block) => loaded.get(b.key))
    again.configure({ buckets: days, dated: true, heading: 'day', metrics })
    expect(again.body(3)).toBe(first.body(3))
    expect(again.anchorY(anchor)).not.toBe(exact)
    // The items arrive: no height changes, yet the anchor moved, and the engine says so.
    fill(block)
    const version = again.version
    expect(again.ingest([block])).toBe(true)
    expect(again.version).not.toBe(version)
    expect(again.body(3)).toBe(first.body(3))
    expect(again.anchorY(anchor)).toBe(exact)
  })

  it('corrects the height of a group drawn before its items were taken in', () => {
    const loaded = new Map<string, BlockData>()
    const { engine, arrive } = engineWith(loaded)
    const block = engine.blocks[1]
    if (!block) throw new Error('a block')
    arrive(block, () => [3000, 4000])
    // Drawing lays it out first (its items were cached); its height is still the estimate.
    const layout = engine.layoutOf(3)
    expect(layout).not.toBeNull()
    expect(engine.body(3)).not.toBe(layout?.height)
    expect(engine.ingest([block])).toBe(true)
    expect(engine.body(3)).toBe(layout?.height)
  })

  it('knows square cells’ heights from the counts alone', () => {
    const engine = new GridEngine({ heights: new Map(), average: null }, () => undefined)
    engine.configure({
      buckets: days,
      dated: true,
      heading: 'day',
      metrics: {
        width: 390,
        tiles: { kind: 'square', columns: 4, gap: 2 },
        header: 44,
        spacing: 4,
      },
    })
    // 9 items: three rows of 96 px cells and two gaps.
    expect(engine.body(0)).toBe(96 * 3 + 2 * 2)
    expect(engine.layoutOf(0)?.rows).toHaveLength(3)
  })
})

describe('the months’ large headings', () => {
  function engineFor(banner: number) {
    const engine = new GridEngine({ heights: new Map(), average: null }, () => undefined)
    engine.configure({
      buckets: days,
      dated: true,
      heading: 'day',
      metrics: { ...metrics, banner },
    })
    return engine
  }

  it('sit above the first day of each month only, and push the groups below down', () => {
    const plain = engineFor(0)
    const months = engineFor(80)
    const starts = months.sections.map((_, i) => months.hasBanner(i))
    const firsts = months.sections.map(
      (s, i) => i === 0 || months.sections[i - 1]?.key.slice(0, 7) !== s.key.slice(0, 7),
    )
    expect(starts).toEqual(firsts)
    expect(plain.sections.some((_, i) => plain.hasBanner(i))).toBe(false)
    const banners = starts.filter(Boolean).length
    expect(months.height - plain.height).toBe(banners * 80)
    for (let i = 0; i < months.sections.length; i += 1) {
      const above = starts.slice(0, i + 1).filter(Boolean).length
      expect(months.bodyTop(i) - plain.bodyTop(i)).toBe(above * 80)
    }
  })

  it('count the items of their month', () => {
    const engine = engineFor(80)
    const i = engine.sections.findIndex((_, n) => engine.hasBanner(n))
    const month = engine.sections[i]?.key.slice(0, 7) ?? ''
    const expected = engine.sections
      .filter((s) => s.key.startsWith(month))
      .reduce((sum, s) => sum + s.count, 0)
    expect(engine.monthCount(i)).toBe(expected)
  })

  it('are not drawn when zoomed out to months', () => {
    const engine = new GridEngine({ heights: new Map(), average: null }, () => undefined)
    engine.configure({
      buckets: days,
      dated: true,
      heading: 'month',
      metrics: { ...metrics, banner: 80 },
    })
    expect(engine.sections.some((_, i) => engine.hasBanner(i))).toBe(false)
  })
})
