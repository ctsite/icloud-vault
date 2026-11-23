import { describe, expect, it } from 'vitest'

import { runEndsAt, runState, type MockRun } from './accounts-seed'
import { createDb } from './db'
import { progressBody, tick } from './sync-sim'

const start = Date.UTC(2026, 10, 24, 10, 0, 0)

function run(partial: Partial<MockRun> = {}): MockRun {
  return {
    id: 'r',
    kind: 'incremental',
    cause: 'manual',
    startedAt: start,
    startedById: null,
    listingMs: 4_000,
    total: 50,
    doneAtStart: 0,
    progressFrom: start + 4_000,
    filesPerSecond: 1,
    bytesPerFile: 1_000_000,
    organizingMs: 3_000,
    previewsMs: 4_000,
    pausedAt: null,
    pausedMs: 0,
    fileStem: 'IMG_',
    ...partial,
  }
}

describe('the sync simulation', () => {
  it('lists, downloads, organizes, makes previews, then finishes', () => {
    const r = run()
    expect(runState(r, start + 1_000).stage).toBe('listing')
    expect(runState(r, start + 14_000)).toMatchObject({ stage: 'downloading', done: 10 })
    expect(runState(r, start + 14_000).secondsLeft).toBe(40)
    expect(runState(r, start + 55_000).stage).toBe('organizing')
    expect(runState(r, start + 58_000).stage).toBe('previews')
    expect(runState(r, start + 62_000).finished).toBe(true)
    expect(runEndsAt(r)).toBe(start + 61_000)
  })

  it('stands still while paused and goes on after', () => {
    const paused = run({ pausedAt: start + 14_000 })
    expect(runState(paused, start + 100_000)).toMatchObject({ stage: 'downloading', done: 10 })
    const resumed = run({ pausedMs: 30_000 })
    expect(runState(resumed, start + 44_000).done).toBe(10)
    expect(runEndsAt(resumed)).toBe(start + 91_000)
  })

  it('continues a run in progress from the files already downloaded', () => {
    const r = run({
      listingMs: 0,
      doneAtStart: 30,
      progressFrom: start + 600_000,
      startedAt: start,
    })
    expect(runState(r, start + 600_000).done).toBe(30)
    expect(runState(r, start + 605_000).done).toBe(35)
  })

  it('finishes runs that are done, and reports progress for the others', () => {
    const db = createDb('admin', new Date(start))
    const hua = db.accounts.find((a) => a.id === 'a_hua')
    if (!hua?.detail.run) throw new Error('Hua has a run')
    const progress = progressBody(db, hua, start)
    expect(progress).toMatchObject({ stage: 'downloading', done: 1_284, total: 3_208 })
    expect(progress?.secondsLeft).toBe(18 * 60)
    tick(db, start + 60 * 60_000)
    expect(hua.detail.run).toBeNull()
    expect(hua.status).toBe('ok')
    expect(hua.detail.runs[0]).toMatchObject({ id: 'r_h1', status: 'succeeded' })
    expect(hua.nextRunAt).not.toBeNull()
  })
})
