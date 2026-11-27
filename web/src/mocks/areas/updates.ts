/**
 * Mock handlers: About, update checks and the upgrade (docs/api/updates.md).
 *
 * An upgrade is described by when it started, so it follows the clock (and
 * Playwright's fake clock): 38 s downloading, 3 s backing up, 3 s stopping,
 * then the server is away while the new version starts (60 s; 72 s when the
 * new version stops and the old one is put back), then 8 s of checks. An
 * upgrade that fails before the stop (the backup) never restarts. While
 * it is away every request fails at network level (`db.serverDownUntil`),
 * set by a timer when the restart begins and, should no timer have run, by
 * the first request of this area that notices it.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockDb } from '../db'
import type { MockKit } from '../kit'

import { updateCheckSettings } from './system'

import { updateMessages } from '@/api/model/updates'
import type {
  InstallMode,
  Message,
  Release,
  Upgrade,
  UpgradeLog,
  UpgradeStep,
  UpgradeView,
  UpdateStatus,
} from '@/api/types'

const second = 1000
const day = 86_400_000

/** When each step begins, from the start (ms). */
export const upgradeTimeline = {
  backup: 38 * second,
  stop: 41 * second,
  /** The service stops; the website is away from here. */
  start: 44 * second,
  /** The new version answers (success). */
  upAgain: 104 * second,
  /** Done (success): 1 min 52 s in all. */
  done: 112 * second,
  /** The old version answers again after a failed start, and the upgrade is over. */
  rolledBack: 116 * second,
} as const

const imageBytes = 206_000_000
const databaseBytes = 12_000_000
const sourceUrl = 'https://github.com/ctsite/icloud-vault'

interface MockUpgrade {
  id: string
  from: string
  to: string
  runner: 'qpkg' | 'docker_socket'
  startedAt: number
  startedById: string | null
  /** The new version will not start (out of memory) and is rolled back. */
  fails: boolean
  /** The database backup fails: the upgrade ends before the service stops. */
  stopsAtBackup?: boolean
  pausedAccountIds: string[]
  /** The outcome has been applied to the state (the version, the audit log). */
  settled: boolean
  /** Screenshots: the upgrade stays where it was at this moment (it never restarts the server). */
  heldAt?: number
}

/** The upgrade's own clock: held ones stop. */
function clockOf(u: MockUpgrade, now: number): number {
  return u.heldAt === undefined ? now : Math.min(now, u.heldAt)
}

interface UpdatesState {
  /** `builtAt` null: a development build. */
  current: { version: string; builtAt: number | null; commit: string }
  /** What GitHub lists, newest first. */
  releases: Release[]
  install: InstallMode
  lastCheckedAt: number | null
  /** The next checks fail (GitHub unreachable). */
  checkFails: boolean
  /** The last check failed. */
  checkError: boolean
  skippedVersion: string | null
  remindAfter: number | null
  upgrade: MockUpgrade | null
  nextUpgradeFails: boolean
  /** The next upgrade stops at the database backup. */
  nextUpgradeStopsAtBackup?: boolean
  /** Why the website cannot upgrade although it looked possible (with `manual`). */
  installProblem?: Message | null
  /** The oldest QNAP package each release can be installed with, from its notes. */
  requiresPackage?: Record<string, string>
  /** The QNAP package installed (for `upgrade.package_too_old`). */
  packageVersion?: string
  /** Releases that name no image to install (`upgrade.no_image`). */
  noImage?: string[]
}

function releases(now: number): Release[] {
  const tag = (v: string) => `${sourceUrl}/releases/tag/v${v}`
  return [
    {
      version: '1.5.0-beta.2',
      publishedAt: new Date(now - 2 * day).toISOString(),
      prerelease: true,
      summary: 'A preview of people and faces, and faster thumbnails on slow disks.',
      notes: {
        added: [
          'People: photos grouped by the faces iCloud recognised.',
          'Thumbnails are made in the background, two at a time on slow disks.',
        ],
        fixed: ['Searching by album name ignored accents.'],
        notes: [
          'Previews may change the database in ways a later release redoes. A backup is made first.',
        ],
      },
      url: tag('1.5.0-beta.2'),
    },
    {
      version: '1.4.0',
      publishedAt: new Date(now - 4 * day).toISOString(),
      prerelease: false,
      summary:
        'Grouping by place, camera and lens filters, and a fix for shared library photos showing twice.',
      notes: {
        added: [
          "The timeline can group photos by where they were taken, so a trip's photos stay together.",
          'Search can filter by camera model and lens.',
          'Webhooks can subscribe to new photos in chosen albums only.',
        ],
        fixed: [
          'Photos from the shared library sometimes appeared twice in the timeline.',
          'Videos longer than an hour showed the wrong length.',
          'Thumbnails of some portrait HEIC photos were turned the wrong way.',
        ],
        notes: [
          'The first start updates the database structure: about 1 minute more for every 100,000 photos. A backup is made first.',
          'Installed with the QNAP package: the package must be 1.2.0 or later; the QTS page offers to upgrade both.',
        ],
      },
      url: tag('1.4.0'),
    },
    {
      version: '1.3.2',
      publishedAt: new Date(now - 22 * day).toISOString(),
      prerelease: false,
      summary: 'Fixes for large libraries and for signing in to Apple again.',
      notes: {
        added: [],
        fixed: [
          'Listing a library of more than 200,000 photos could stop halfway.',
          'Signing in to Apple again sometimes asked for the code twice.',
        ],
        notes: [],
      },
      url: tag('1.3.2'),
    },
  ]
}

function seed(now: number): UpdatesState {
  const all = releases(now)
  return {
    current: {
      version: '1.3.2',
      builtAt: Date.parse(all[2]?.publishedAt ?? '') || now,
      commit: '4e1c9a7',
    },
    releases: all,
    install: 'qpkg',
    lastCheckedAt: now - 40 * 60_000,
    checkFails: false,
    checkError: false,
    skippedVersion: null,
    remindAfter: null,
    upgrade: null,
    nextUpgradeFails: false,
    // As 1.4.0's notes say: the QNAP package must be 1.2.0 or later.
    requiresPackage: { '1.4.0': '1.2.0' },
  }
}

export function updatesState(db: MockDb): UpdatesState {
  const existing = db.areas.updates as UpdatesState | undefined
  if (existing) return existing
  const created = seed(Date.now())
  db.areas.updates = created
  return created
}

/** Compares versions such as 1.4.0 and 1.5.0-beta.2 (a pre-release comes before its release). */
export function compareVersions(a: string, b: string): number {
  const parse = (v: string) => {
    const [core = '', pre] = v.split('-', 2)
    return { core: core.split('.').map((n) => Number(n) || 0), pre: pre ? pre.split('.') : null }
  }
  const x = parse(a)
  const y = parse(b)
  for (let i = 0; i < Math.max(x.core.length, y.core.length); i += 1) {
    const d = (x.core[i] ?? 0) - (y.core[i] ?? 0)
    if (d !== 0) return Math.sign(d)
  }
  if (!x.pre && !y.pre) return 0
  if (!x.pre) return 1
  if (!y.pre) return -1
  for (let i = 0; i < Math.max(x.pre.length, y.pre.length); i += 1) {
    const p = x.pre[i]
    const q = y.pre[i]
    if (p === undefined) return -1
    if (q === undefined) return 1
    const np = Number(p)
    const nq = Number(q)
    const d = !Number.isNaN(np) && !Number.isNaN(nq) ? np - nq : p < q ? -1 : p > q ? 1 : 0
    if (d !== 0) return Math.sign(d)
  }
  return 0
}

/** The newest release newer than the one running, in the chosen channels. */
function available(db: MockDb, state: UpdatesState): Release | null {
  const previews = updateCheckSettings(db).includePrereleases
  return (
    state.releases
      .filter((r) => previews || !r.prerelease)
      .filter((r) => compareVersions(r.version, state.current.version) > 0)
      .sort((a, b) => compareVersions(b.version, a.version))[0] ?? null
  )
}

type Phase = { step: UpgradeStep; stepStartedAt: number } | { finishedAt: number; ok: boolean }

/** Where an upgrade is at `now`. */
export function phaseAt(u: MockUpgrade, now: number): Phase {
  const t = upgradeTimeline
  const e = clockOf(u, now) - u.startedAt
  const at = (ms: number) => u.startedAt + ms
  if (e < t.backup) return { step: 'download', stepStartedAt: at(0) }
  if (e < t.stop) return { step: 'backup', stepStartedAt: at(t.backup) }
  if (u.stopsAtBackup) return { finishedAt: at(t.stop), ok: false }
  if (e < t.start) return { step: 'stop', stepStartedAt: at(t.stop) }
  if (u.fails) {
    if (e < t.rolledBack) return { step: 'start', stepStartedAt: at(t.start) }
    return { finishedAt: at(t.rolledBack), ok: false }
  }
  if (e < t.upAgain) return { step: 'start', stepStartedAt: at(t.start) }
  if (e < t.done) return { step: 'verify', stepStartedAt: at(t.upAgain) }
  return { finishedAt: at(t.done), ok: true }
}

/** When the server is away during an upgrade: [from, until). */
export function awayWindow(u: MockUpgrade): [number, number] {
  const t = upgradeTimeline
  // An upgrade that stops at the backup never takes the server away.
  if (u.stopsAtBackup) return [0, 0]
  return [u.startedAt + t.start, u.startedAt + (u.fails ? t.rolledBack : t.upAgain)]
}

function remindNow(db: MockDb, state: UpdatesState, now: number): Release | null {
  const offer = available(db, state)
  if (!offer) return null
  if (offer.version === state.skippedVersion) return null
  if (state.remindAfter !== null && state.remindAfter > now) return null
  if (state.upgrade && 'step' in phaseAt(state.upgrade, now)) return null
  return offer
}

/**
 * Brings the state up to `now`: the server goes away when an upgrade
 * restarts it, a finished upgrade changes the version, and the navigation's
 * dot (`db.update`) follows. Returns whether an upgrade just finished.
 */
export function settleUpdates(db: MockDb, now = Date.now()): boolean {
  const state = updatesState(db)
  const u = state.upgrade
  let finished = false
  if (u && !u.settled) {
    const [from, until] = awayWindow(u)
    const held = u.heldAt !== undefined
    if (!held && now >= from && now < until && db.serverDownUntil < until) {
      db.serverDownUntil = until
    }
    const phase = phaseAt(u, now)
    if ('finishedAt' in phase) {
      u.settled = true
      finished = true
      if (phase.ok) {
        const release = state.releases.find((r) => r.version === u.to)
        state.current = {
          version: u.to,
          builtAt: release ? Date.parse(release.publishedAt) : phase.finishedAt,
          commit: '9b07d3e',
        }
        db.audit.push(
          auditEntry(db, phase.finishedAt, 'upgrade.done', updateMessages.auditUpgradeDone, {
            version: u.to,
          }),
        )
      } else {
        db.audit.push(
          auditEntry(
            db,
            phase.finishedAt,
            'upgrade.rolled_back',
            updateMessages.auditUpgradeRolledBack,
            {
              version: u.to,
              from: u.from,
            },
          ),
        )
      }
    }
  }
  const remind = remindNow(db, state, now)
  db.update = remind ? { version: remind.version } : null
  return finished
}

/** An entry by the service itself (no actor), as the server writes them. */
function auditEntry(
  db: MockDb,
  at: number,
  action: string,
  message: string,
  args: Record<string, string>,
): MockDb['audit'][number] {
  db.nextId += 1
  return {
    id: `au_${db.nextId}`,
    at,
    actorUserId: null,
    actorName: null,
    action,
    message,
    args,
    accountId: null,
    targetType: null,
    targetId: null,
    detail: {},
  }
}

/** As the server starts each log line: an RFC 3339 time in UTC. */
function clock(ms: number): string {
  return new Date(ms).toISOString()
}

/** The upgrade's log (English, as the service writes it), up to `now`. */
export function upgradeLog(u: MockUpgrade, when: number): string[] {
  const now = clockOf(u, when)
  const t = upgradeTimeline
  const at = (ms: number) => u.startedAt + ms
  const lines: [number, string][] = [
    [at(0), `Upgrade from ${u.from} to ${u.to} started`],
    [at(1_000), `Downloading icloud-vault ${u.to} (206 MB)`],
    [at(t.backup - 1_000), 'Download complete; the image digest matches the release'],
    [at(t.backup), `Backing up the database to icloud-vault-${u.from}.db`],
  ]
  if (u.stopsAtBackup) {
    lines.push(
      [at(t.stop - 1_000), 'Cannot copy the database: no space left on device'],
      [at(t.stop), `The upgrade stopped: ${backupFailedEnglish}`],
    )
    return lines.filter(([when]) => when <= now).map(([when, text]) => `${clock(when)} ${text}`)
  }
  lines.push(
    [at(t.stop), 'Pausing syncs at a safe point'],
    [at(t.start - 1_000), `Stopping icloud-vault ${u.from}`],
    [at(t.start), `Starting icloud-vault ${u.to}`],
  )
  if (u.fails) {
    lines.push(
      [at(t.start + 2_000), 'Updating the database structure: 0042_place_groups'],
      [at(t.start + 58_000), 'The process was ended by the system (out of memory)'],
      [at(t.start + 60_000), `icloud-vault ${u.to} stopped (out of memory)`],
      [at(t.start + 61_000), `Rolling back to icloud-vault ${u.from}`],
      [at(t.rolledBack - 1_000), `icloud-vault ${u.from} passed the health check`],
      [at(t.rolledBack), 'Upgrade rolled back; syncs continue'],
    )
  } else {
    lines.push(
      [at(t.start + 2_000), 'Updating the database structure: 0042_place_groups'],
      [at(t.upAgain), `icloud-vault ${u.to} answers`],
      [at(t.done - 1_000), `icloud-vault ${u.to} passed the health check`],
      [at(t.done), 'Upgrade finished; syncs continue'],
    )
  }
  return lines.filter(([when]) => when <= now).map(([when, text]) => `${clock(when)} ${text}`)
}

/** The backup's failure, as its log line has it (in English, filled in). */
const backupFailedEnglish =
  "The database couldn't be copied before the upgrade (about 41 MB is free in the data folder). Free up space there and try again."

function upgradeBody(db: MockDb, state: UpdatesState, u: MockUpgrade, now: number): Upgrade {
  const t = upgradeTimeline
  const phase = phaseAt(u, now)
  const e = clockOf(u, now) - u.startedAt
  const user = db.users.find((x) => x.id === u.startedById)
  const release = state.releases.find((r) => r.version === u.to)
  const running = 'step' in phase
  const failed = !running && !phase.ok
  // As the server: a new version that stops says so, with the reason the container gives;
  // an upgrade that stops before the restart changed nothing.
  const summary: Message = u.stopsAtBackup
    ? { code: 'upgrade.not_started', message: updateMessages.notStarted, args: {} }
    : {
        code: 'upgrade.new_version_stopped',
        message: updateMessages.newVersionStopped,
        args: {},
      }
  const reason: Message = u.stopsAtBackup
    ? {
        code: 'upgrade.backup_failed',
        message: updateMessages.backupFailed,
        args: { freeBytes: 41_000_000 },
      }
    : {
        code: 'upgrade.out_of_memory',
        message: updateMessages.outOfMemory,
        args: { freeBytes: 180_000_000 },
      }
  const restartedAt = u.stopsAtBackup
    ? null
    : u.fails
      ? !running
        ? u.startedAt + t.rolledBack
        : null
      : e >= t.upAgain
        ? u.startedAt + t.upAgain
        : null
  return {
    id: u.id,
    from: u.from,
    to: u.to,
    runner: u.runner,
    state: running ? 'running' : phase.ok ? 'succeeded' : 'rolled_back',
    step: running ? phase.step : u.stopsAtBackup ? 'backup' : u.fails ? 'start' : 'verify',
    stepStartedAt: new Date(
      running
        ? phase.stepStartedAt
        : u.startedAt + (u.stopsAtBackup ? t.backup : u.fails ? t.start : t.upAgain),
    ).toISOString(),
    startedAt: new Date(u.startedAt).toISOString(),
    startedBy: user
      ? {
          id: user.id,
          username: user.username,
          displayName: user.displayName,
          avatarColor: user.avatarColor,
        }
      : null,
    finishedAt: running ? null : new Date(phase.finishedAt).toISOString(),
    download: {
      doneBytes: Math.round(Math.min(imageBytes, (imageBytes * e) / t.backup)),
      totalBytes: imageBytes,
      // A decimal, as the server measures it.
      seconds: e >= t.backup ? (t.backup - 400) / second : null,
    },
    backup:
      e >= t.stop && !u.stopsAtBackup
        ? { fileName: `icloud-vault-${u.from}.db`, sizeBytes: databaseBytes }
        : null,
    pausedAccounts: u.pausedAccountIds
      .map((id) => db.accounts.find((a) => a.id === id))
      .filter((a) => a !== undefined)
      .map((a) => ({ id: a.id, name: a.name })),
    restartedAt: restartedAt === null ? null : new Date(restartedAt).toISOString(),
    newFeatures: release?.notes.added ?? [],
    failure: failed ? { summary, reason, log: upgradeLog(u, now).slice(-6) } : null,
  }
}

function statusBody(db: MockDb, state: UpdatesState, now: number): UpdateStatus {
  const offer = available(db, state)
  const own = state.releases.find((r) => r.version === state.current.version) ?? null
  return {
    current: {
      version: state.current.version,
      builtAt:
        state.current.builtAt === null ? null : new Date(state.current.builtAt).toISOString(),
      commit: state.current.commit,
      release: own,
    },
    install: {
      mode: state.install,
      canUpgrade: state.install !== 'manual',
      problem: state.install === 'manual' ? (state.installProblem ?? null) : null,
      commands: state.install === 'manual' ? ['docker compose pull', 'docker compose up -d'] : [],
    },
    sourceUrl,
    lastCheckedAt:
      state.lastCheckedAt === null ? null : new Date(state.lastCheckedAt).toISOString(),
    checkError: state.checkError
      ? { code: 'update.check_failed', message: updateMessages.checkFailed, args: {} }
      : null,
    available: offer,
    availableRequiresPackage: offer ? (state.requiresPackage?.[offer.version] ?? null) : null,
    skippedVersion: state.skippedVersion,
    remindAfter:
      state.remindAfter !== null && state.remindAfter > now
        ? new Date(state.remindAfter).toISOString()
        : null,
    remind: remindNow(db, state, now) !== null,
    upgrade: state.upgrade ? upgradeBody(db, state, state.upgrade, now) : null,
  }
}

/** A check against GitHub (instant in the mock). */
function check(state: UpdatesState, now: number) {
  if (state.checkFails) {
    state.checkError = true
    return
  }
  state.checkError = false
  state.lastCheckedAt = now
}

/** Checks again when the last one is older than this and checks are automatic. */
const checkEveryMs = 6 * 3_600_000

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route, store } = kit

  const timers = new Set<ReturnType<typeof setTimeout>>()

  /** Settles the state and tells administrators when an upgrade just ended. */
  function settle(db: MockDb, now = Date.now()) {
    if (settleUpdates(db, now)) kit.publish('updates.changed', {}, 'administrators')
  }

  /** Timers for the moments an upgrade restarts the server and finishes, so they happen unobserved too. */
  function schedule() {
    for (const timer of timers) clearTimeout(timer)
    timers.clear()
    const u = updatesState(store.get()).upgrade
    if (!u || u.settled || u.heldAt !== undefined) return
    const [away] = awayWindow(u)
    const end =
      u.startedAt +
      (u.stopsAtBackup
        ? upgradeTimeline.stop
        : u.fails
          ? upgradeTimeline.rolledBack
          : upgradeTimeline.done)
    for (const when of u.stopsAtBackup ? [end] : [away, end]) {
      const wait = when - Date.now()
      if (wait < 0) continue
      const timer = setTimeout(() => {
        timers.delete(timer)
        settle(store.get())
        store.save()
      }, wait)
      timers.add(timer)
    }
  }

  function admin() {
    const db = store.get()
    const user = kit.signedIn(db)
    if (!user) return kit.problem(401, 'auth.unauthenticated')
    if (!kit.isAdmin(user)) return kit.problem(403, 'auth.forbidden')
    settle(db)
    // The upgrade restarted the server just now: this request fails like the rest.
    if (Date.now() < db.serverDownUntil) return HttpResponse.error()
    return { db, user, state: updatesState(db) }
  }

  // An upgrade in progress when the mock starts (a reload, a tweak) keeps its timers.
  if (typeof window !== 'undefined') schedule()

  return [
    http.get(
      `${base}/updates`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, state } = found
        const now = Date.now()
        const automatic = updateCheckSettings(db).automatic
        if (
          automatic &&
          (state.lastCheckedAt === null || now - state.lastCheckedAt > checkEveryMs)
        ) {
          check(state, now)
          settle(db, now)
        }
        return HttpResponse.json(statusBody(db, state, now))
      }),
    ),

    http.post(
      `${base}/updates/check`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, state } = found
        const now = Date.now()
        check(state, now)
        settle(db, now)
        kit.publish('updates.changed', {}, 'administrators')
        return HttpResponse.json(statusBody(db, state, now))
      }),
    ),

    http.post(
      `${base}/updates/skip`,
      route(async ({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user, state } = found
        const body = await kit.readJson<{ version: string }>(request)
        const offer = available(db, state)
        if (!offer || body.version !== offer.version) {
          return kit.problem(409, 'update.version_unavailable', {
            message: updateMessages.versionUnavailable,
            args: { version: body.version ?? '' },
          })
        }
        state.skippedVersion = offer.version
        kit.audit(db, {
          actor: user,
          action: 'updates.skip',
          message: updateMessages.auditSkip,
          args: { actor: user.displayName, version: offer.version },
          detail: { version: offer.version },
        })
        settle(db)
        kit.publish('updates.changed', {}, 'administrators')
        return HttpResponse.json(statusBody(db, state, Date.now()))
      }),
    ),

    http.delete(
      `${base}/updates/skip`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user, state } = found
        const version = state.skippedVersion
        state.skippedVersion = null
        if (version) {
          kit.audit(db, {
            actor: user,
            action: 'updates.unskip',
            message: updateMessages.auditUnskip,
            args: { actor: user.displayName, version },
            detail: { version },
          })
        }
        settle(db)
        kit.publish('updates.changed', {}, 'administrators')
        return HttpResponse.json(statusBody(db, state, Date.now()))
      }),
    ),

    http.post(
      `${base}/updates/remind-later`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, state } = found
        state.remindAfter = Date.now() + 7 * day
        settle(db)
        kit.publish('updates.changed', {}, 'administrators')
        return HttpResponse.json(statusBody(db, state, Date.now()))
      }),
    ),

    http.post(
      `${base}/upgrade`,
      route(async ({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user, state } = found
        const body = await kit.readJson<{ version: string }>(request)
        const now = Date.now()
        if (state.install === 'manual') {
          return kit.problem(409, 'upgrade.manual_only', { message: updateMessages.manualOnly })
        }
        if (state.upgrade && 'step' in phaseAt(state.upgrade, now)) {
          return kit.problem(409, 'upgrade.in_progress', { message: updateMessages.inProgress })
        }
        const offer = available(db, state)
        if (!offer || body.version !== offer.version) {
          return kit.problem(409, 'update.version_unavailable', {
            message: updateMessages.versionUnavailable,
            args: { version: body.version ?? '' },
          })
        }
        if (state.noImage?.includes(offer.version)) {
          return kit.problem(409, 'upgrade.no_image', {
            message: updateMessages.noImage,
            args: { version: offer.version },
          })
        }
        const required = state.requiresPackage?.[offer.version]
        if (
          state.install === 'qpkg' &&
          required &&
          state.packageVersion &&
          compareVersions(state.packageVersion, required) < 0
        ) {
          return kit.problem(409, 'upgrade.package_too_old', {
            message: updateMessages.packageTooOld,
            args: { version: offer.version, required },
          })
        }
        db.nextId += 1
        state.upgrade = {
          id: `up_${db.nextId}`,
          from: state.current.version,
          to: offer.version,
          runner: state.install,
          startedAt: now,
          startedById: user.id,
          fails: state.nextUpgradeFails,
          stopsAtBackup: state.nextUpgradeStopsAtBackup ?? false,
          pausedAccountIds: db.accounts
            .filter((a) => a.detail.run?.pausedAt === null)
            .map((a) => a.id),
          settled: false,
        }
        state.nextUpgradeFails = false
        state.nextUpgradeStopsAtBackup = false
        kit.audit(db, {
          actor: user,
          action: 'upgrade.start',
          message: updateMessages.auditUpgradeStart,
          args: { actor: user.displayName, version: offer.version },
          detail: { from: state.current.version, to: offer.version },
        })
        settle(db, now)
        schedule()
        kit.publish('updates.changed', {}, 'administrators')
        return HttpResponse.json(upgradeBody(db, state, state.upgrade, now), { status: 202 })
      }),
    ),

    http.get(
      `${base}/upgrade`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, state } = found
        const now = Date.now()
        return HttpResponse.json<UpgradeView>({
          upgrade: state.upgrade ? upgradeBody(db, state, state.upgrade, now) : null,
        })
      }),
    ),

    http.get(
      `${base}/upgrade/log`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        const { state } = found
        if (!state.upgrade) return kit.problem(404, 'not_found')
        return HttpResponse.json<UpgradeLog>({ lines: upgradeLog(state.upgrade, Date.now()) })
      }),
    ),
  ]
}

function startUpgrade(
  db: MockDb,
  agoMs: number,
  fails = false,
  held = false,
  stopsAtBackup = false,
) {
  const state = updatesState(db)
  const offer = available(db, state)
  const to = offer?.version ?? '1.4.0'
  state.upgrade = {
    id: 'up_1',
    from: state.current.version,
    to,
    runner: state.install === 'docker_socket' ? 'docker_socket' : 'qpkg',
    startedAt: Date.now() - agoMs,
    startedById: 'u_ming',
    fails,
    stopsAtBackup,
    pausedAccountIds: stopsAtBackup ? [] : ['a_hua'],
    settled: false,
    ...(held ? { heldAt: Date.now() } : {}),
  }
  settleUpdates(db)
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** The server is unreachable for the next 30 seconds (as while an upgrade restarts it). */
  'server-down-30s': (db) => {
    db.serverDownUntil = Date.now() + 30_000
  },
  /** The server answers again now (ends an outage such as `sessions-unreachable` starts). */
  'server-back': (db) => {
    db.serverDownUntil = 0
  },
  /** Installed with Docker, and the container may use the Docker socket. */
  'install-docker-socket': (db) => {
    updatesState(db).install = 'docker_socket'
  },
  /** Installed with Docker Compose and no socket: upgrades run on the host. */
  'install-manual': (db) => {
    updatesState(db).install = 'manual'
  },
  /** 1.4.0 is running: nothing newer. */
  'up-to-date': (db) => {
    const state = updatesState(db)
    const release = state.releases.find((r) => r.version === '1.4.0')
    state.current = {
      version: '1.4.0',
      builtAt: release ? Date.parse(release.publishedAt) : Date.now(),
      commit: '9b07d3e',
    }
    settleUpdates(db)
  },
  /** Previews are offered too: 1.5.0-beta.2. */
  'preview-channel': (db) => {
    updateCheckSettings(db).includePrereleases = true
    settleUpdates(db)
  },
  /** GitHub could not be reached at the last check (and still cannot). */
  'update-check-fails': (db) => {
    const state = updatesState(db)
    state.checkFails = true
    state.checkError = true
  },
  /** An administrator skipped 1.4.0. */
  'update-skipped': (db) => {
    updatesState(db).skippedVersion = '1.4.0'
    settleUpdates(db)
  },
  /** An administrator asked to be reminded in a week. */
  'update-remind-later': (db) => {
    updatesState(db).remindAfter = Date.now() + 7 * day
    settleUpdates(db)
  },
  /** An upgrade to 1.4.0 has been downloading for 24 seconds (62%), and stays there. */
  'upgrade-downloading': (db) => {
    startUpgrade(db, 23_560, false, true)
  },
  /** An upgrade is about to restart the server (in 8 seconds). */
  'upgrade-stopping': (db) => {
    startUpgrade(db, upgradeTimeline.start - 8_000)
  },
  /** The upgrade to 1.4.0 finished a minute ago. */
  'upgrade-succeeded': (db) => {
    startUpgrade(db, upgradeTimeline.done + 60_000)
  },
  /** The upgrade to 1.4.0 failed a minute ago and 1.3.2 was put back. */
  'upgrade-rolled-back': (db) => {
    startUpgrade(db, upgradeTimeline.rolledBack + 60_000, true)
  },
  /** The next upgrade will fail to start and be rolled back. */
  'upgrade-will-fail': (db) => {
    updatesState(db).nextUpgradeFails = true
  },
  /** The upgrade to 1.4.0 stopped at the database backup a minute ago: nothing changed. */
  'upgrade-not-started': (db) => {
    startUpgrade(db, upgradeTimeline.stop + 60_000, false, false, true)
  },
  /** Docker Compose with a Docker socket the service can't use: it says why it can't upgrade. */
  'install-socket-unusable': (db) => {
    const state = updatesState(db)
    state.install = 'manual'
    state.installProblem = {
      code: 'install.socket_unusable',
      message: updateMessages.socketUnusable,
      args: {},
    }
  },
  /** A development build: no build date. */
  'development-build': (db) => {
    updatesState(db).current.builtAt = null
  },
  /** 1.4.0 needs the QNAP package 1.2.0, and 1.1.0 is installed. */
  'package-too-old': (db) => {
    const state = updatesState(db)
    state.requiresPackage = { '1.4.0': '1.2.0' }
    state.packageVersion = '1.1.0'
  },
  /** 1.4.0 names no image that can be installed from here. */
  'upgrade-no-image': (db) => {
    updatesState(db).noImage = ['1.4.0']
  },
}
