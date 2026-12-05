/**
 * Mock handlers: iCloud accounts in detail, their settings, sync control,
 * sync history and failures, held deletions, viewers and removal
 * (docs/api/accounts.md). The list (`GET /accounts`) is in the core,
 * ../handlers.ts.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import { actingAs } from '../acting'
import { runState, type MockRun } from '../accounts-seed'
import type { MockAccount, MockDb, MockUser } from '../db'
import { nextScheduled, progressBody } from '../sync-sim'
import type { MockKit } from '../kit'
import {
  accountFolderBody,
  checkAccountFolder,
  fail,
  folderBusy,
  moveBody,
  ownersDefault,
  startMove,
  tickFolders,
} from '../folders'

import { filesBytes, filesFolderOf, olderFilesFolder, runFileCounts, setFileViewer } from './files'
import { activeRunFor } from './free-space'
import { trashHeld } from './trash'

import { accountFieldMessages, accountMessages, folderMessages } from '@/api/model/accounts'
import { linkMessages } from '@/api/model/link'
import { userMessages } from '@/api/model/users'
import type {
  AccountDetail,
  AccountUpdate,
  Filters,
  Message,
  MessageArgs,
  OwnerChange,
  OwnerPreview,
  RemovalPreview,
  RemovalResult,
  RemoveAccountRequest,
  RetryFailuresRequest,
  RetryFailuresResult,
  Schedule,
  SyncFailureList,
  SyncRun,
  SyncRunList,
  ViewerCandidates,
} from '@/api/types'
import { parseTemplate } from '@/features/link/template'

const second = 1000
const minute = 60 * second
const hour = 60 * minute
const day = 24 * hour
/** The service's limit on requests to iCloud at a time per account (the engine's default). */
const concurrencyLimit = 4

/** The account a user may open: administrators any, the owner and viewers theirs. */
function findFor(kit: MockKit, db: MockDb, user: MockUser, id: string): MockAccount | null {
  const account = db.accounts.find((a) => a.id === id)
  if (!account) return null
  if (kit.isAdmin(user) || account.ownerId === user.id || account.viewerIds.includes(user.id)) {
    return account
  }
  return null
}

/** Administrators manage every account; the owner manages their own. */
export function canManage(kit: MockKit, user: MockUser, account: MockAccount): boolean {
  return kit.isAdmin(user) || account.ownerId === user.id
}

export function detailBody(
  kit: MockKit,
  db: MockDb,
  user: MockUser,
  account: MockAccount,
): AccountDetail {
  const list = kit.accountSummary(db, user, account)
  const d = account.detail
  const owner = db.users.find((u) => u.id === account.ownerId)
  const root = db.roots.find((r) => d.backupPath.startsWith(`${r.path}/`))
  const freeSpaceReason: Message | null =
    account.ownerId !== user.id
      ? {
          code: 'free_space.not_owner',
          message: accountMessages.notOwner,
          // As the server, which names nobody with a question mark.
          args: { owner: owner?.displayName ?? '?' },
        }
      : d.policy.mode === 'mirror'
        ? { code: 'free_space.mirror_mode', message: accountMessages.mirrorMode, args: {} }
        : account.status === 'disabled'
          ? { code: 'free_space.account_disabled', message: accountMessages.disabled, args: {} }
          : account.status === 'needs_reauth'
            ? { code: 'free_space.needs_reauth', message: accountMessages.needsReauth, args: {} }
            : null
  return {
    ...list,
    statusDetail: account.status === 'disabled' ? null : d.statusDetail,
    createdAt: new Date(d.createdAt).toISOString(),
    enabled: account.status !== 'disabled',
    concurrency: d.concurrency ?? null,
    policy: d.policy,
    schedule: d.schedule,
    versions: d.versions,
    // Album names are the account's content: those who only manage it read none.
    filters: kit.canSee(user, account) ? d.filters : { ...d.filters, albums: [] },
    signIn: {
      state: account.status === 'needs_reauth' ? 'expired' : 'valid',
      passwordStored: d.passwordStored,
      realm: d.realm,
    },
    backupFolder: {
      path: d.backupPath,
      usedBytes: d.usedBytes,
      freeBytes: root ? root.freeBytes : null,
      template: d.template,
    },
    vault: { freedBytes: d.freedBytes, onlyInVaultCount: d.onlyInVaultCount },
    freeSpace: { allowed: freeSpaceReason === null, reason: freeSpaceReason },
    held: d.held
      ? {
          count: d.held.count,
          heldAt: new Date(d.held.heldAt).toISOString(),
          usualPerDay: d.held.usualPerDay,
          notified: [owner, ...db.users.filter((u) => kit.isAdmin(u) && u.id !== owner?.id)]
            .filter((u): u is MockUser => !!u)
            .slice(0, 1)
            .map(kit.summary),
        }
      : null,
    canManage: canManage(kit, user, account),
    folder: accountFolderBody(account, olderFilesFolder(db, account)),
    folderMove: moveBody(db, account),
    sharedAlbums: sharedAlbumsBody(account),
  }
}

/** The account's shared albums: none synced in the mock yet (docs/api/shared-albums.md). */
function sharedAlbumsBody(account: MockAccount): AccountDetail['sharedAlbums'] {
  const enabled = account.detail.sharedAlbums ?? true
  return {
    enabled,
    follow: false,
    followSince: null,
    // On but not synced: shared albums are kept only in an account folder.
    blocked:
      enabled && !account.detail.accountFolder
        ? {
            code: 'shared_albums.needs_account_folder',
            message:
              "Shared albums are kept only in an account folder. Move this account's folders into one to sync them.",
            args: {},
          }
        : null,
    albums: 0,
    owned: 0,
    subscribed: 0,
    notShared: 0,
    items: 0,
    bytes: 0,
    failing: 0,
    held: [],
  }
}

function runBody(
  kit: MockKit,
  db: MockDb,
  run: MockAccount['detail']['runs'][number],
  files: SyncRun['counts']['files'] = null,
): SyncRun {
  const starter = run.startedById ? db.users.find((u) => u.id === run.startedById) : undefined
  return {
    id: run.id,
    kind: run.kind,
    cause: run.cause,
    status: run.status,
    startedAt: new Date(run.startedAt).toISOString(),
    finishedAt: kit.iso(run.finishedAt),
    startedBy: starter ? kit.summary(starter) : null,
    counts: {
      added: run.added,
      updated: run.updated,
      leftIcloud: run.leftIcloud,
      failed: run.failed,
      files,
    },
    error: run.error,
  }
}

function conflict(kit: MockKit, code: string, message: string, args = {}) {
  return kit.problem(409, code, { message, args })
}

/** Ends the run in progress as cancelled, with a history record. */
function cancelRun(account: MockAccount, now: number) {
  const run = account.detail.run
  if (!run) return
  const state = runState(run, now)
  account.detail.runs.unshift({
    id: run.id,
    kind: run.kind,
    cause: run.cause,
    status: 'cancelled',
    startedAt: run.startedAt,
    finishedAt: now,
    startedById: run.startedById,
    added: Math.max(0, state.done - run.doneAtStart),
    updated: 0,
    leftIcloud: 0,
    failed: 0,
    error: null,
  })
  account.detail.run = null
}

/** A new run that downloads `total` files at a steady pace. */
function newRun(
  db: MockDb,
  user: MockUser | null,
  now: number,
  cause: MockRun['cause'],
  total: number,
): MockRun {
  db.nextId += 1
  return {
    id: `r_${db.nextId}`,
    kind: 'incremental',
    cause,
    startedAt: now,
    startedById: user?.id ?? null,
    listingMs: 4_000,
    total,
    doneAtStart: 0,
    progressFrom: now + 4_000,
    filesPerSecond: Math.max(total / 75, 0.2),
    bytesPerFile: 10_200_000,
    organizingMs: 3_000,
    previewsMs: 4_000,
    pausedAt: null,
    pausedMs: 0,
    fileStem: 'IMG_',
  }
}

/** What removing an account would take away: its items, and the files written for them. */
function removalPreview(db: MockDb, account: MockAccount): RemovalPreview {
  return {
    name: account.name,
    accountFolder: account.detail.accountFolder ?? null,
    backupFolder: account.detail.backupPath,
    items: account.itemCount,
    // Originals, edited versions and Live Photo videos: a little more than one per item.
    files: Math.round(account.itemCount * 1.15),
    backupBytes: account.detail.usedBytes,
    filesFolder: filesFolderOf(db, account),
    driveFiles: filesFolderOf(db, account) ? Math.round(filesBytes(db, account) / 3_000_000) : 0,
    driveBytes: filesBytes(db, account),
  }
}

/** Starts a run now: someone's manual sync, a retry, or the one after signing in to Apple again. */
export function startRun(
  db: MockDb,
  account: MockAccount,
  user: MockUser | null,
  now: number,
  cause: MockRun['cause'],
  total: number,
) {
  account.detail.run = newRun(db, user, now, cause, total)
  account.status = 'syncing'
  account.statusSince = now
  account.detail.statusDetail = null
}

const hhmm = /^([01]\d|2[0-3]):[0-5]\d$/
const isoDay = /^\d{4}-\d{2}-\d{2}$/
const mediaKinds = new Set(['photo', 'video', 'live'])

type FieldProblems = Record<string, { code: string; message: string; args?: MessageArgs }>

/** A request body as it may arrive: any part may be missing. */
type UpdateBody = Omit<AccountUpdate, 'schedule' | 'filters'> & {
  schedule?: Partial<Schedule>
  filters?: Partial<Filters>
}

function validDay(value: string): boolean {
  return isoDay.test(value) && !Number.isNaN(Date.parse(`${value}T00:00:00Z`))
}

/** Five fields of numbers, ranges, lists, steps or `*` (the engine's cron, roughly). */
const cronField = /^(\*|\d+(-\d+)?)(\/\d+)?(,(\*|\d+(-\d+)?)(\/\d+)?)*$/

function checkSchedule(schedule: Partial<Schedule>, fields: FieldProblems) {
  const cron = schedule.cron?.trim() ?? ''
  const every = schedule.everyMinutes
  if (cron) {
    const parts = cron.split(/\s+/)
    if (parts.length !== 5 || !parts.every((part) => cronField.test(part))) {
      fields['schedule.cron'] = {
        code: 'schedule.cron_invalid',
        message: accountFieldMessages.cronInvalid,
      }
    }
  } else if (
    every === null ||
    every === undefined ||
    !Number.isInteger(every) ||
    every < 15 ||
    every > 7 * 1440
  ) {
    // Without cron the interval is needed.
    fields['schedule.everyMinutes'] = {
      code: 'schedule.interval_invalid',
      message: accountFieldMessages.intervalInvalid,
    }
  }
  const windows = schedule.windows ?? []
  if (
    windows.length > 8 ||
    windows.some((w) => !hhmm.test(w.start) || !hhmm.test(w.end) || w.start === w.end)
  ) {
    fields['schedule.windows'] = {
      code: 'schedule.window_invalid',
      message: accountFieldMessages.windowInvalid,
    }
  }
}

function checkFilters(filters: Partial<Filters>, fields: FieldProblems) {
  for (const key of ['from', 'to'] as const) {
    const value = filters[key]
    if (value !== null && value !== undefined && !validDay(value)) {
      fields[`filters.${key}`] = {
        code: 'filters.date_invalid',
        message: accountFieldMessages.dateInvalid,
      }
    }
  }
  if (filters.from && filters.to && !fields['filters.from'] && !fields['filters.to']) {
    if (filters.from > filters.to) {
      fields['filters.to'] = {
        code: 'filters.range_invalid',
        message: accountFieldMessages.dateRangeInvalid,
      }
    }
  }
  const recent = filters.recent
  if (recent !== null && recent !== undefined && (!Number.isInteger(recent) || recent < 1)) {
    fields['filters.recent'] = {
      code: 'filters.recent_invalid',
      message: accountFieldMessages.recentInvalid,
    }
  }
  if ((filters.media ?? []).some((kind) => !mediaKinds.has(kind))) {
    fields['filters.media'] = {
      code: 'filters.media_invalid',
      message: accountFieldMessages.mediaInvalid,
    }
  }
  const albums = filters.albums ?? []
  if (albums.length > 100 || albums.some((name) => !name || name.length > 200)) {
    fields['filters.albums'] = { code: 'value.invalid', message: accountFieldMessages.valueInvalid }
  }
}

function numberRange(field: string, min: number, max: number, fields: FieldProblems) {
  fields[field] = {
    code: 'range.invalid',
    message: accountFieldMessages.numberRange,
    args: { min, max },
  }
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  /** Common start of a request about one account: signed in, allowed to see it. */
  function load(params: Record<string, string | readonly string[] | undefined>) {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    const account = findFor(kit, db, user, String(params.id))
    if (!account) return { error: kit.problem(404, 'not_found') }
    return { db, user, account }
  }

  /** The same, for a change: the owner or an administrator. */
  function loadToManage(params: Record<string, string | readonly string[] | undefined>) {
    const found = load(params)
    if ('error' in found) return found
    if (!canManage(kit, found.user, found.account)) {
      return { error: kit.problem(403, 'auth.forbidden') }
    }
    return found
  }

  /** Administrators only, before anything else (the server's `Admin` extractor). */
  function adminFirst() {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return kit.problem(401, 'auth.unauthenticated')
    if (!kit.isAdmin(user)) return kit.problem(403, 'auth.forbidden')
    return null
  }

  function changed(account: MockAccount) {
    kit.publish('account.updated', { accountId: account.id }, 'everyone')
  }

  function audited(
    db: MockDb,
    user: MockUser,
    account: MockAccount,
    action: string,
    message: string,
    detail: Record<string, unknown> = {},
  ) {
    kit.audit(db, {
      actor: user,
      action,
      message,
      args: message.includes('{action}')
        ? { actor: user.displayName, action }
        : { actor: user.displayName },
      accountId: account.id,
      targetType: 'account',
      targetId: account.id,
      detail,
    })
  }

  return [
    http.get(
      `${base}/accounts/:id`,
      route(({ params }) => {
        const found = load(params)
        if ('error' in found) return found.error
        return HttpResponse.json(detailBody(kit, found.db, found.user, found.account))
      }),
    ),

    // Change the settings, or turn the account off and on (administrators).
    http.patch(
      `${base}/accounts/:id`,
      route(async ({ params, request }) => {
        const found = loadToManage(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        const body = await kit.readJson<UpdateBody>(request)
        if (body.enabled !== undefined && !kit.isAdmin(user)) {
          return kit.problem(403, 'auth.forbidden')
        }
        const fields: FieldProblems = {}
        const name = typeof body.name === 'string' ? body.name.trim() : undefined
        if (body.name !== undefined && (!name || Array.from(name).length > 100)) {
          fields.name = { code: 'name.invalid', message: accountFieldMessages.nameInvalid }
        }
        if (body.schedule) checkSchedule(body.schedule, fields)
        if (body.filters) checkFilters(body.filters, fields)
        const template = typeof body.template === 'string' ? body.template : undefined
        if (template !== undefined && (template.length > 300 || !parseTemplate(template).ok)) {
          fields.template = {
            code: 'template.invalid',
            message: accountFieldMessages.templateInvalid,
          }
        }
        const concurrency = body.concurrency
        if (
          concurrency !== undefined &&
          concurrency !== null &&
          (!Number.isInteger(concurrency) || concurrency < 1 || concurrency > concurrencyLimit)
        ) {
          numberRange('concurrency', 1, concurrencyLimit, fields)
        }
        if (body.policy) {
          const mode = body.policy.mode as string
          if (mode !== 'vault' && mode !== 'mirror') {
            fields['policy.mode'] = {
              code: 'value.invalid',
              message: accountFieldMessages.valueInvalid,
            }
          }
          const days = body.policy.mirrorAfterDays
          if (!Number.isInteger(days) || days < 0 || days > 365) {
            fields['policy.mirrorAfterDays'] = {
              code: 'policy.days_invalid',
              message: accountFieldMessages.daysInvalid,
            }
          }
          const trash = body.policy.trashDays
          if (trash !== undefined && (!Number.isInteger(trash) || trash < 1 || trash > 365)) {
            numberRange('policy.trashDays', 1, 365, fields)
          }
        }
        // A password can be forgotten here; keeping one again needs signing in with it.
        if (body.savePassword === true && !account.detail.passwordStored) {
          fields.savePassword = {
            code: 'value.invalid',
            message: accountFieldMessages.valueInvalid,
          }
        }
        if (Object.keys(fields).length > 0) return kit.validation(fields)

        const d = account.detail
        const now = Date.now()
        const turningMirrorOn = body.policy?.mode === 'mirror' && d.policy.mode !== 'mirror'
        if (turningMirrorOn && body.confirmMirror !== true) {
          return conflict(kit, 'account.mirror_unconfirmed', accountMessages.mirrorUnconfirmed)
        }
        // While iCloud storage is being freed (a run in the free-space area), mirror mode waits.
        if (turningMirrorOn && (d.freeing || activeRunFor(db, account.id))) {
          return conflict(kit, 'account.freeing_space', accountMessages.freeingSpace)
        }

        const changedKeys: Record<string, boolean> = {}
        if (name !== undefined && name !== account.name) {
          account.name = name
          changedKeys.display_name = true
        }
        if (body.schedule) {
          d.schedule = {
            enabled: body.schedule.enabled ?? d.schedule.enabled,
            everyMinutes: body.schedule.cron ? null : (body.schedule.everyMinutes ?? null),
            cron: body.schedule.cron ?? null,
            windows: (body.schedule.windows ?? []).map((w) => ({ start: w.start, end: w.end })),
          }
          if (account.status === 'ok' || account.status === 'new') {
            account.nextRunAt = nextScheduled(account, now)
          }
          changedKeys.schedule = true
        }
        if (body.versions) {
          d.versions = { ...d.versions, ...body.versions }
          changedKeys.options = true
        }
        if (body.filters) {
          d.filters = {
            albums: body.filters.albums ?? [],
            from: body.filters.from ?? null,
            to: body.filters.to ?? null,
            media: body.filters.media ?? [],
            recent: body.filters.recent ?? null,
          }
          changedKeys.filters = true
        }
        if (template !== undefined) {
          d.template = template
          changedKeys.layout_template = true
        }
        if (concurrency !== undefined) {
          d.concurrency = concurrency
          changedKeys.options = true
        }
        if (body.savePassword === false) {
          // Forgotten, with the sealed password itself.
          d.passwordStored = false
          changedKeys.save_password = true
        }
        if (Object.keys(changedKeys).length > 0) {
          audited(
            db,
            user,
            account,
            'account.update',
            '{actor} changed an iCloud account.',
            changedKeys,
          )
        }
        let turned: boolean | null = null
        if (body.enabled === false && account.status !== 'disabled') {
          cancelRun(account, now)
          d.statusBeforeDisable =
            account.status === 'needs_reauth' || account.status === 'error' ? account.status : null
          account.status = 'disabled'
          account.statusSince = now
          account.nextRunAt = null
          turned = false
        } else if (body.enabled === true && account.status === 'disabled') {
          account.status = d.statusBeforeDisable ?? (account.lastSuccessAt ? 'ok' : 'new')
          d.statusBeforeDisable = null
          account.statusSince = now
          account.nextRunAt =
            account.status === 'ok' || account.status === 'new' ? nextScheduled(account, now) : null
          turned = true
        }
        if (body.policy) {
          const mode = body.policy.mode === 'mirror' ? 'mirror' : 'vault'
          d.policy = {
            mode,
            mirrorAfterDays: body.policy.mirrorAfterDays,
            trashDays: body.policy.trashDays ?? d.policy.trashDays,
            mirrorSince:
              mode === 'mirror' ? (d.policy.mirrorSince ?? new Date(now).toISOString()) : null,
          }
          // Back in vault mode nothing here follows iCloud, so a hold ends with the photos kept.
          if (mode === 'vault') d.held = null
          audited(db, user, account, 'account.vault_policy', '{actor} changed an iCloud account.', {
            mode,
            mirrorAfterDays: d.policy.mirrorAfterDays,
            trashDays: d.policy.trashDays,
          })
        }
        // Turning it off or on is an entry of its own, as the catalog writes it.
        if (turned !== null) {
          audited(
            db,
            user,
            account,
            turned ? 'account.enable' : 'account.disable',
            turned
              ? '{actor} turned on an iCloud account.'
              : '{actor} turned off an iCloud account.',
          )
        }
        changed(account)
        return HttpResponse.json(detailBody(kit, db, user, account))
      }),
    ),

    // What removing would take away (administrators).
    http.get(
      `${base}/accounts/:id/removal`,
      route(({ params }) => {
        const admin = adminFirst()
        if (admin) return admin
        const found = load(params)
        if ('error' in found) return found.error
        return HttpResponse.json<RemovalPreview>(removalPreview(found.db, found.account))
      }),
    ),

    // Remove the account: administrators only. The backup folder's files stay unless
    // `files: erase` (with the name typed again) deletes those this service wrote.
    http.delete(
      `${base}/accounts/:id`,
      route(async ({ params, request }) => {
        const admin = adminFirst()
        if (admin) return admin
        const found = load(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        const text = await request.text()
        const body = text ? (JSON.parse(text) as Partial<RemoveAccountRequest>) : null
        const files = body?.files as string | undefined
        if (body && files !== undefined && files !== 'keep' && files !== 'erase') {
          return kit.validation({
            files: { code: 'value.invalid', message: accountFieldMessages.valueInvalid },
          })
        }
        const erase = files === 'erase'
        if (erase && (body?.confirmName ?? '').trim() !== account.name.trim()) {
          return kit.validation({
            confirmName: {
              code: 'account.remove_confirmation',
              message: accountMessages.removeConfirmation,
            },
          })
        }
        const total = removalPreview(db, account).files
        db.accounts = db.accounts.filter((a) => a.id !== account.id)
        db.notifications = db.notifications.filter((n) => n.accountId !== account.id)
        audited(db, user, account, 'account.delete', '{actor} removed an iCloud account.', {
          files: erase ? 'erase' : 'keep',
        })
        changed(account)
        if (!body) return new HttpResponse(null, { status: 204 })
        return HttpResponse.json<RemovalResult>({
          filesErased: erase ? total : 0,
          filesKept: erase ? 0 : total,
        })
      }),
    ),

    // Another owner (administrators); the owner before stays, as a viewer.
    http.put(
      `${base}/accounts/:id/owner`,
      route(async ({ params, request }) => {
        const admin = adminFirst()
        if (admin) return admin
        const found = load(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        const body = await kit.readJson<OwnerChange>(request)
        // Nobody makes themself the owner of someone else's account.
        if (body.userId === user.id && account.ownerId !== user.id) {
          return kit.problem(403, 'access.self_grant_forbidden', {
            message: userMessages.selfGrantForbidden,
          })
        }
        const owner = db.users.find((u) => u.id === body.userId && !u.disabled)
        if (!owner) {
          return kit.validation({
            userId: { code: 'owner.required', message: linkMessages.ownerRequired },
          })
        }
        if (folderBusy(account)) {
          return kit.problem(409, 'account.folder_moving', { message: folderMessages.moving })
        }
        if (owner.id !== account.ownerId) {
          // The account folder moves to the new owner's folder, unless a person chose it.
          const waiting = account.detail.folderMove?.state === 'waiting'
          const to = ownersDefault(db, account, owner.id)
          if (account.detail.accountFolder && !account.detail.customFolder && to) {
            startMove(db, account, {
              cause: 'owner',
              to,
              custom: false,
              olderFiles: null,
              ownerBefore: account.ownerId,
              ownerAfter: owner.id,
              now: Date.now(),
            })
          } else if (
            waiting &&
            account.detail.folderMove &&
            !account.detail.folderMove.custom &&
            to
          ) {
            // A planned move to a default place goes to the new owner's default instead.
            const move = account.detail.folderMove
            move.to = to
            move.rows = move.rows.map((row) => ({
              ...row,
              to: row.what === 'files' ? `${to}/files` : `${to}/photos`,
            }))
            if (move.cause === 'owner') move.ownerAfter = owner.id
          }
          const previous = db.users.find((u) => u.id === account.ownerId) ?? null
          account.viewerIds = account.viewerIds.filter((id) => id !== owner.id)
          if (previous && !account.viewerIds.includes(previous.id)) {
            account.viewerIds.push(previous.id)
          }
          // The owner before keeps the files too.
          if (previous) setFileViewer(db, account, previous.id, true)
          setFileViewer(db, account, owner.id, false)
          account.ownerId = owner.id
          db.vault[owner.id] ??= { freedBytes: 0, onlyInVaultCount: 0, trashCount: 0 }
          // As the server: an action of its own, naming the owner before when there was one.
          kit.audit(db, {
            actor: user,
            action: 'account.owner_change',
            message: previous
              ? '{actor} made {target} the owner of an iCloud account; {previous}, the owner before, can still see it as a viewer.'
              : '{actor} made {target} the owner of an iCloud account.',
            args: {
              actor: user.displayName,
              target: owner.displayName,
              ...(previous ? { previous: previous.displayName } : {}),
            },
            accountId: account.id,
            targetType: 'user',
            targetId: owner.id,
            detail: { role: 'owner', previousOwnerName: previous?.displayName ?? null },
          })
          changed(account)
        }
        return HttpResponse.json(detailBody(kit, db, user, account))
      }),
    ),

    http.get(
      `${base}/accounts/:id/runs`,
      route(({ params, request }) => {
        const found = load(params)
        if ('error' in found) return found.error
        const url = new URL(request.url)
        const limit = Math.min(100, Number(url.searchParams.get('limit') ?? 20) || 20)
        const before = url.searchParams.get('before')
        const runs = found.account.detail.runs
        const start = before ? runs.findIndex((r) => r.id === before) + 1 : 0
        const page = runs.slice(start, start + limit)
        const body: SyncRunList = {
          items: page.map((run) =>
            runBody(kit, found.db, run, runFileCounts(found.db, found.user, found.account, run.id)),
          ),
          next: start + limit < runs.length ? (page.at(-1)?.id ?? null) : null,
        }
        return HttpResponse.json(body)
      }),
    ),

    http.get(
      `${base}/accounts/:id/failures`,
      route(({ params }) => {
        const found = load(params)
        if ('error' in found) return found.error
        // An administrator who may not see the photos gets no file names.
        const sees = kit.canSee(found.user, found.account)
        const body: SyncFailureList = {
          items: found.account.detail.failures.map((f) => ({
            id: f.id,
            runId: f.runId,
            fileName: sees ? f.fileName : '',
            stage: f.stage,
            reason: f.reason,
            retryable: f.retryable,
            createdAt: new Date(f.createdAt).toISOString(),
          })),
        }
        return HttpResponse.json(body)
      }),
    ),

    // Queue failed items again; a run with cause `retry` downloads them.
    http.post(
      `${base}/accounts/:id/failures/retry`,
      route(async ({ params, request }) => {
        const found = loadToManage(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        if (account.status === 'needs_reauth') {
          return conflict(kit, 'account.needs_reauth', accountMessages.needsReauth)
        }
        if (account.status === 'disabled') {
          return conflict(kit, 'account.disabled', accountMessages.disabled)
        }
        const refused = tooSoon(kit, account, Date.now())
        if (refused) return refused
        const body = await kit.readJson<RetryFailuresRequest>(request)
        const ids = Array.isArray(body.ids) ? body.ids : null
        const chosen = account.detail.failures.filter(
          (f) => f.retryable && (ids === null || ids.includes(f.id)),
        )
        account.detail.failures = account.detail.failures.filter((f) => !chosen.includes(f))
        const now = Date.now()
        if (chosen.length > 0 && !account.detail.run) {
          account.detail.run = newRun(db, user, now, 'retry', chosen.length)
          account.status = 'syncing'
          account.statusSince = now
          account.detail.statusDetail = null
          account.detail.syncWait = null
        }
        changed(account)
        return HttpResponse.json<RetryFailuresResult>({ queued: chosen.length })
      }),
    ),

    // Start a sync now.
    http.post(
      `${base}/accounts/:id/sync`,
      route(({ params }) => {
        const found = loadToManage(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        if (folderBusy(account))
          return conflict(kit, 'account.folder_moving', folderMessages.moving)
        if (account.detail.run) {
          return conflict(kit, 'sync.already_running', accountMessages.alreadyRunning)
        }
        if (account.status === 'needs_reauth') {
          return conflict(kit, 'account.needs_reauth', accountMessages.needsReauth)
        }
        if (account.status === 'disabled') {
          return conflict(kit, 'account.disabled', accountMessages.disabled)
        }
        const now = Date.now()
        const refused = tooSoon(kit, account, now)
        if (refused) return refused
        account.detail.run = newRun(db, user, now, 'manual', 50)
        account.status = 'syncing'
        account.statusSince = now
        account.detail.statusDetail = null
        account.detail.syncWait = null
        changed(account)
        return HttpResponse.json(progressBody(db, account, now), { status: 202 })
      }),
    ),

    ...(['pause', 'resume', 'cancel'] as const).map((action) =>
      http.post(
        `${base}/accounts/:id/sync/${action}`,
        route(({ params }) => {
          const found = loadToManage(params)
          if ('error' in found) return found.error
          const { db, account } = found
          const run = account.detail.run
          if (!run) return conflict(kit, 'sync.not_running', accountMessages.notRunning)
          const now = Date.now()
          if (action === 'pause' && run.pausedAt === null) run.pausedAt = now
          if (action === 'resume' && run.pausedAt !== null) {
            run.pausedMs += now - run.pausedAt
            run.pausedAt = null
          }
          if (action === 'cancel') {
            cancelRun(account, now)
            account.status = account.lastSuccessAt ? 'ok' : 'new'
            account.statusSince = now
            account.nextRunAt = nextScheduled(account, now)
            changed(account)
            return new HttpResponse(null, { status: 204 })
          }
          changed(account)
          return HttpResponse.json(progressBody(db, account, now))
        }),
      ),
    ),

    // Mirror mode: let the held deletions go to the vault's trash, or keep the photos.
    http.post(
      `${base}/accounts/:id/held/:decision`,
      route(({ params }) => {
        const decision = String(params.decision)
        if (decision !== 'confirm' && decision !== 'keep') return kit.problem(404, 'not_found')
        const found = loadToManage(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        const held = account.detail.held
        if (!held) return conflict(kit, 'account.nothing_held', accountMessages.nothingHeld)
        if (decision === 'confirm') {
          // They go to the vault's trash and wait out the trash period there before the
          // purge; the account's item and vault-only counts drop with them (./trash.ts).
          trashHeld(db, account, held.count)
        }
        account.detail.held = null
        audited(
          db,
          user,
          account,
          decision === 'confirm' ? 'deletions.confirm' : 'deletions.dismiss',
          '{actor}: {action}.',
          { kept: decision === 'keep' ? held.count : 0 },
        )
        changed(account)
        return HttpResponse.json(detailBody(kit, db, user, account))
      }),
    ),

    // The account folder: another folder (the whole account folder moves there).
    http.put(
      `${base}/accounts/:id/folder`,
      route(async ({ params, request }) => {
        const found = loadToManage(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        if (folderBusy(account))
          return conflict(kit, 'account.folder_moving', folderMessages.moving)
        const body = await kit.readJson<{ folder: string }>(request)
        const asked = (typeof body.folder === 'string' ? body.folder : '')
          .trim()
          .replace(/\/+$/, '')
        if (asked && asked === account.detail.accountFolder) {
          return kit.validation({
            folder: { code: 'folder.unchanged', message: folderMessages.unchanged },
          })
        }
        const checked = checkAccountFolder(db, asked, (a) => filesFolderOf(db, a), account)
        if (!checked.ok) {
          return kit.validation({ folder: { code: checked.code, message: checked.message } })
        }
        startMove(db, account, {
          cause: 'choose',
          to: checked.path,
          custom: checked.path !== ownersDefault(db, account),
          olderFiles: olderFilesFolder(db, account),
          now: Date.now(),
        })
        audited(db, user, account, 'account.update', '{actor} changed an iCloud account.', {
          folder: checked.path,
        })
        changed(account)
        return HttpResponse.json(detailBody(kit, db, user, account))
      }),
    ),

    // Try a move that failed again: the same place, or the owner's default worked out again.
    http.post(
      `${base}/accounts/:id/folder/retry`,
      route(({ params }) => {
        const found = loadToManage(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        const move = account.detail.folderMove
        if (move?.state !== 'failed') {
          return conflict(kit, 'folder.nothing_to_retry', folderMessages.nothingToRetry)
        }
        const to = move.custom ? move.to : (ownersDefault(db, account) ?? move.to)
        if (!to) return conflict(kit, 'folder.nothing_to_retry', folderMessages.nothingToRetry)
        const next = startMove(db, account, {
          cause: move.cause,
          to,
          custom: move.custom,
          olderFiles: olderFilesFolder(db, account),
          ownerBefore: move.ownerBefore,
          ownerAfter: move.ownerAfter,
          now: Date.now(),
        })
        // The mock's way to fail again: a retry tweak keeps the reason.
        if (account.detail.folderMoveFailsAgain && move.reason) {
          fail(db, account, next, move.reason, Date.now())
        }
        changed(account)
        return HttpResponse.json(detailBody(kit, db, user, account))
      }),
    ),

    // Put the notice of the last finished move away (a stuck one stays).
    http.post(
      `${base}/accounts/:id/folder/dismiss`,
      route(({ params }) => {
        const found = loadToManage(params)
        if ('error' in found) return found.error
        const { account } = found
        const move = account.detail.folderMove
        if (move && (move.state === 'done' || move.state === 'failed')) {
          account.detail.folderMove = null
          changed(account)
        }
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    // What giving the account to someone would do to its folder (administrators).
    http.get(
      `${base}/accounts/:id/owner/preview`,
      route(({ params, request }) => {
        const admin = adminFirst()
        if (admin) return admin
        const found = load(params)
        if ('error' in found) return found.error
        const { db, account } = found
        const userId = new URL(request.url).searchParams.get('userId') ?? ''
        const owner = db.users.find((u) => u.id === userId && !u.disabled)
        if (!owner) {
          return kit.validation({
            userId: { code: 'owner.required', message: linkMessages.ownerRequired },
          })
        }
        const d = account.detail
        const planned = d.folderMove?.state === 'waiting' ? d.folderMove : null
        const custom = d.accountFolder ? (d.customFolder ?? false) : (planned?.custom ?? false)
        const older = !d.accountFolder
        const to = custom ? null : ownersDefault(db, account, owner.id)
        const body: OwnerPreview = {
          moves:
            !custom && !older && owner.id !== account.ownerId && !!to && to !== d.accountFolder,
          custom,
          older,
          from: d.accountFolder ?? d.backupPath,
          to,
        }
        return HttpResponse.json(body)
      }),
    ),

    // Who could be added as a viewer: enabled users other than the owner, the viewers and
    // the caller (while signed in as someone, the super administrator too).
    http.get(
      `${base}/accounts/:id/viewer-candidates`,
      route(({ params }) => {
        const found = loadToManage(params)
        if ('error' in found) return found.error
        const { db, account, user } = found
        const left = new Set([account.ownerId, ...account.viewerIds, user.id])
        const impersonator = actingAs(db)
        if (impersonator) left.add(impersonator.id)
        // As the server: enabled users only, by display name.
        const body: ViewerCandidates = {
          items: db.users
            .filter((u) => !u.disabled && !left.has(u.id))
            .sort((a, b) => a.displayName.localeCompare(b.displayName))
            .map(kit.summary),
        }
        return HttpResponse.json(body)
      }),
    ),

    // Who can see the account: add or remove a viewer.
    http.put(
      `${base}/accounts/:id/viewers/:userId`,
      route(async ({ params, request }) => {
        const found = loadToManage(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        // Photos, or photos and files: a new viewer sees the photos only unless `files` says so.
        const body = await kit.readJson<{ files: boolean }>(request)
        const files = typeof body.files === 'boolean' ? body.files : undefined
        // Nobody gives themself access (any body), the super administrator included.
        if (params.userId === user.id && account.ownerId !== user.id) {
          return kit.problem(403, 'access.self_grant_forbidden', {
            message: userMessages.selfGrantForbidden,
          })
        }
        // A disabled user cannot be given access (404, as the server).
        const viewer = db.users.find((u) => u.id === params.userId && !u.disabled)
        if (!viewer) return kit.problem(404, 'not_found')
        if (viewer.id === account.ownerId) {
          return conflict(kit, 'account.owner_is_not_viewer', accountMessages.ownerIsNotViewer)
        }
        if (!account.viewerIds.includes(viewer.id)) {
          account.viewerIds.push(viewer.id)
          setFileViewer(db, account, viewer.id, files ?? false)
          kit.audit(db, {
            actor: user,
            action: 'access.grant',
            message: '{actor} gave {target} access to an iCloud account.',
            args: { actor: user.displayName, target: viewer.displayName },
            accountId: account.id,
            targetType: 'user',
            targetId: viewer.id,
            detail: { files: files ?? false },
          })
          changed(account)
        } else {
          const change = setFileViewer(db, account, viewer.id, files)
          if (change) {
            kit.audit(db, {
              actor: user,
              action: change === 'granted' ? 'access.files_grant' : 'access.files_revoke',
              message:
                change === 'granted'
                  ? '{actor} let {target} see the files of an iCloud account.'
                  : '{actor} stopped {target} seeing the files of an iCloud account.',
              args: { actor: user.displayName, target: viewer.displayName },
              accountId: account.id,
              targetType: 'user',
              targetId: viewer.id,
            })
            changed(account)
          }
        }
        return HttpResponse.json(detailBody(kit, db, user, account))
      }),
    ),

    http.delete(
      `${base}/accounts/:id/viewers/:userId`,
      route(({ params }) => {
        const found = loadToManage(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        const viewer = db.users.find((u) => u.id === params.userId)
        if (!viewer || !account.viewerIds.includes(viewer.id)) {
          return kit.problem(404, 'not_found')
        }
        account.viewerIds = account.viewerIds.filter((id) => id !== viewer.id)
        setFileViewer(db, account, viewer.id, false)
        kit.audit(db, {
          actor: user,
          action: 'access.revoke',
          message: '{actor} removed the access of {target} to an iCloud account.',
          args: { actor: user.displayName, target: viewer.displayName },
          accountId: account.id,
          targetType: 'user',
          targetId: viewer.id,
        })
        changed(account)
        return HttpResponse.json(detailBody(kit, db, user, account))
      }),
    ),
  ]
}

/**
 * As the server: while Apple's request to slow down lasts after a run it
 * stopped, a manual sync (or retrying failures) is refused with the time left.
 */
function tooSoon(kit: MockKit, account: MockAccount, now: number) {
  const wait = account.detail.syncWait
  if (account.status !== 'error' || !wait || wait.until <= now) return null
  const seconds = Math.max(1, Math.ceil((wait.until - now) / 1000))
  const minutes = Math.ceil(seconds / 60)
  return kit.problem(429, 'sync.too_soon', {
    message: minutes === 1 ? accountMessages.tooSoonMinute : accountMessages.tooSoon,
    args: { minutes, retryAfterSeconds: seconds, retryAt: new Date(wait.until).toISOString() },
  })
}

function ming(db: MockDb): MockAccount | undefined {
  return db.accounts.find((a) => a.id === 'a_ming')
}

/** A manual sync of Ming's iCloud: 31 of 50 downloaded, about a minute to go. */
function mingSyncing(db: MockDb) {
  const account = ming(db)
  if (!account) return
  const now = Date.now()
  account.status = 'syncing'
  account.statusSince = now - minute
  account.detail.run = {
    id: 'r_m6',
    kind: 'incremental',
    cause: 'manual',
    startedAt: now - 47_000,
    startedById: 'u_ming',
    listingMs: 0,
    total: 50,
    doneAtStart: 31,
    // Holds at 31 for a few seconds, so a picture taken now shows the same numbers.
    progressFrom: now + 15_000,
    filesPerSecond: 19 / 70,
    bytesPerFile: 25_000_000,
    organizingMs: 3_000,
    previewsMs: 4_000,
    pausedAt: null,
    pausedMs: 0,
    fileStem: 'IMG_',
  }
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** Ming's iCloud in mirror mode, holding back 1,240 deletions found this morning. */
  'held-deletions': (db) => {
    const account = ming(db)
    if (!account) return
    const today = new Date()
    account.detail.policy = {
      mode: 'mirror',
      mirrorAfterDays: 7,
      trashDays: 30,
      mirrorSince: new Date(today.getTime() - 40 * day).toISOString(),
    }
    account.detail.held = {
      count: 1_240,
      heldAt: new Date(today.getFullYear(), today.getMonth(), today.getDate(), 3, 8).getTime(),
      usualPerDay: 20,
    }
  },
  /** Ming's iCloud in mirror mode (7 days), nothing held. */
  'ming-mirror': (db) => {
    const account = ming(db)
    if (!account) return
    account.detail.policy = {
      mode: 'mirror',
      mirrorAfterDays: 7,
      trashDays: 30,
      mirrorSince: new Date(Date.now() - 40 * day).toISOString(),
    }
  },
  'ming-syncing': mingSyncing,
  /** The same sync, paused by Ming. */
  'ming-paused': (db) => {
    mingSyncing(db)
    const run = ming(db)?.detail.run
    if (run) {
      run.progressFrom = Date.now()
      run.pausedAt = Date.now()
    }
  },
  /** Ming's iCloud was imported from the command line: never verified with a code here. */
  'ming-never-verified': (db) => {
    const account = ming(db)
    if (account) account.detail.lastVerifiedAt = null
  },
  /** Ming's iCloud is freeing up iCloud storage: mirror mode cannot be turned on meanwhile. */
  'ming-freeing': (db) => {
    const account = ming(db)
    if (account) account.detail.freeing = true
  },
  /** Hua (a user) may view Ming's iCloud. */
  'hua-views-ming': (db) => {
    const account = ming(db)
    if (account && !account.viewerIds.includes('u_hua')) account.viewerIds.push('u_hua')
  },
  /** Ming's iCloud with a long history (30 runs), so it loads a page at a time. */
  'ming-long-history': (db) => {
    const account = ming(db)
    if (!account) return
    const last = account.detail.runs.at(-1)
    const from = last?.startedAt ?? Date.now()
    for (let i = 1; account.detail.runs.length < 30; i += 1) {
      const startedAt = from - i * day
      account.detail.runs.push({
        id: `r_old${i}`,
        kind: 'incremental',
        cause: 'schedule',
        status: 'succeeded',
        startedAt,
        finishedAt: startedAt + 8 * minute,
        startedById: null,
        added: (i * 7) % 23,
        updated: i % 3,
        leftIcloud: i % 4 === 0 ? 1 : 0,
        failed: 0,
        error: null,
      })
    }
  },
  /** Meiling (an administrator) no longer views Ming's iCloud: she manages it without its photos. */
  'meiling-off-ming': (db) => {
    const account = ming(db)
    if (account) account.viewerIds = account.viewerIds.filter((id) => id !== 'u_meiling')
  },
  /** Ming's iCloud has no owner (the server allows it; an administrator gives it one). */
  'ming-no-owner': (db) => {
    const account = ming(db)
    if (account) account.ownerId = ''
  },
  /**
   * The sync status with Apple slowing down (board SyncMenuRunning): Ming's
   * manual sync has its photos done and is on the files; Hua's first sync was
   * stopped by Apple, which asked for 15 minutes.
   */
  'sync-throttled': (db) => {
    mingSyncing(db)
    const run = ming(db)?.detail.run
    if (run) {
      run.forced = {
        stage: 'files',
        done: 12,
        total: 12,
        secondsLeft: 360,
        files: { done: 120, total: 860, bytesDone: 1_200_000_000, bytesTotal: 8_600_000_000 },
      }
    }
    const hua = db.accounts.find((a) => a.id === 'a_hua')
    if (!hua) return
    const now = Date.now()
    hua.detail.run = null
    hua.status = 'error'
    hua.statusSince = now - 2 * minute
    hua.detail.statusDetail = {
      code: 'sync.throttled',
      message: accountMessages.throttled,
      args: { retryAfterSeconds: 900 },
    }
    hua.detail.syncWait = { until: now + 13 * minute, fromApple: true }
    // The schedule tries again tomorrow at 03:00.
    const tomorrow = new Date(now)
    hua.nextRunAt = new Date(
      tomorrow.getFullYear(),
      tomorrow.getMonth(),
      tomorrow.getDate() + 1,
      3,
      0,
    ).getTime()
  },
  /**
   * Someone else just started Ming's sync, and the list read before does not
   * show it yet. It holds there, so it is still running when the page asks to
   * start one, however long the page took to get that far.
   */
  'sync-started-elsewhere': (db) => {
    mingSyncing(db)
    const run = ming(db)?.detail.run
    if (run) {
      run.unlisted = true
      run.progressFrom = Date.now() + 60 * minute
    }
  },
  /** The same, but Apple named no time (the service waits 15 minutes). */
  'sync-throttled-no-time': (db) => {
    const hua = db.accounts.find((a) => a.id === 'a_hua')
    if (!hua) return
    const now = Date.now()
    hua.detail.run = null
    hua.status = 'error'
    hua.statusSince = now - minute
    hua.detail.statusDetail = {
      code: 'sync.throttled',
      message: accountMessages.throttled,
      args: { retryAfterSeconds: null },
    }
    hua.detail.syncWait = { until: now + 14 * minute, fromApple: false }
  },
  /**
   * Ming's iCloud stopped (the disk was full), and Apple asked to slow down
   * too, but the list does not say so yet: only "Retry" finds out.
   */
  'sync-throttled-unlisted': (db) => {
    const account = ming(db)
    if (!account) return
    const now = Date.now()
    account.detail.run = null
    account.status = 'error'
    account.statusSince = now - 30 * minute
    account.detail.statusDetail = {
      code: 'sync.disk_full',
      message: accountMessages.diskFull,
      args: { freeBytes: 2_100_000_000, failures: 5 },
    }
    account.detail.syncWait = { until: now + 9 * minute, fromApple: true, unlisted: true }
  },
  /** Ming's manual sync waits: Apple asked to slow down for two minutes. */
  'sync-waiting': (db) => {
    mingSyncing(db)
    const run = ming(db)?.detail.run
    if (run) run.waitingUntil = Date.now() + 2 * minute
  },
  /** Every account Ming sees is fine (none syncing, none needing anyone). */
  'sync-all-fine': (db) => {
    const now = Date.now()
    for (const account of db.accounts) {
      if (account.status === 'disabled') continue
      account.detail.run = null
      account.status = 'ok'
      account.statusSince = now - 9 * hour
      account.lastSuccessAt = now - 9 * hour
      account.detail.statusDetail = null
      account.nextRunAt = now + 6 * hour
    }
  },
  /** Hua sees two accounts as a viewer and owns none (board SyncMenuViewer). */
  'sync-viewer': (db) => {
    db.accounts = db.accounts.filter((a) => a.id !== 'a_hua')
    for (const account of db.accounts) {
      if (account.id === 'a_ming' || account.id === 'a_meiling') {
        if (!account.viewerIds.includes('u_hua')) account.viewerIds.push('u_hua')
      }
    }
  },
  /** No iCloud account at all. */
  'no-accounts': (db) => {
    db.accounts = []
    db.notifications = db.notifications.filter((n) => n.accountId === null)
  },
  /**
   * Every account of the older layout (before account folders): the photos
   * in `<root>/<name>`, the files beside them in `<photos folder>-files`.
   */
  'folders-older': (db) => {
    for (const account of db.accounts) olderLayout(account)
  },
  /** After the upgrade, Ming's folders wait to move until it is certain there is no going back (board AccountMoveWait). */
  'move-waiting': (db) => {
    const account = upgradeMove(db)
    if (account?.detail.folderMove) {
      account.detail.folderMove.state = 'waiting'
      account.detail.folderMove.startedAt = null
      account.detail.folderMove.notBefore = Date.now() + 20 * minute
    }
  },
  /** As `move-waiting`, until the new version has run long enough to stay. */
  'move-waiting-upgrade': (db) => {
    const account = upgradeMove(db)
    if (account?.detail.folderMove) {
      account.detail.folderMove.state = 'waiting'
      account.detail.folderMove.startedAt = null
      account.detail.folderMove.waitsForUpgrade = true
    }
  },
  /** Ming's folders moving to the account folder, a while yet (board AccountMoveRun). */
  'move-moving': (db) => {
    const move = upgradeMove(db)?.detail.folderMove
    if (move) {
      move.startedAt = Date.now() - 30 * second
      move.takesMs = hour
    }
  },
  /** Ming's folders moved a minute ago, in 4 seconds (board AccountMoveDone). */
  'move-done': (db) => {
    const account = upgradeMove(db)
    const move = account?.detail.folderMove
    if (!account || !move) return
    const now = Date.now()
    move.startedAt = now - minute - 4 * second
    move.takesMs = 4 * second
    tickFolders(db, now)
  },
  /** Ming's folders did not move: the account folder is there already (board AccountMoveFailed). */
  'move-failed': (db) => {
    const account = upgradeMove(db)
    const move = account?.detail.folderMove
    if (!account || !move?.to) return
    move.startedAt = Date.now() - 2 * minute
    fail(
      db,
      account,
      move,
      { code: 'target_exists', args: { path: move.to } },
      Date.now() - 2 * minute,
    )
  },
  /** Ming's folders stopped half way and could not be put back: no sync until someone looks. */
  'move-stuck': (db) => {
    const account = upgradeMove(db)
    const move = account?.detail.folderMove
    if (!account || !move) return
    move.startedAt = Date.now() - 6 * minute
    fail(db, account, move, { code: 'undo_failed', args: {} }, Date.now() - 5 * minute, true)
  },
  /** A failed move fails again when tried again. */
  'move-fails-again': (db) => {
    const account = ming(db)
    if (account) account.detail.folderMoveFailsAgain = true
  },
  /** The moving move of any account ends now. */
  'move-finish': (db) => {
    for (const account of db.accounts) {
      const move = account.detail.folderMove
      if (move?.state === 'moving') {
        move.takesMs = 0
        move.startedAt = Date.now() - 1
      }
    }
    tickFolders(db, Date.now())
  },
  /**
   * Ming made Meiling the owner of his iCloud at 16:02: its account folder
   * moves to hers (board AccountMoveOwner); Ming stays as a viewer.
   */
  'move-owner': (db) => {
    const account = ming(db)
    if (!account?.detail.accountFolder) return
    const now = Date.now()
    account.ownerId = 'u_meiling'
    account.viewerIds = [...account.viewerIds.filter((v) => v !== 'u_meiling'), 'u_ming']
    const to = ownersDefault(db, account, 'u_meiling')
    if (!to) return
    const move = startMove(db, account, {
      cause: 'owner',
      to,
      custom: false,
      olderFiles: null,
      ownerBefore: 'u_ming',
      ownerAfter: 'u_meiling',
      now: now - 20 * second,
    })
    move.takesMs = hour
  },
}

/** Where the older layout kept each seeded account's photos. */
const olderPaths: Record<string, string> = {
  a_ming: '/icloud/ming',
  a_hua: '/icloud/hua',
  a_meiling: '/icloud/meiling',
  a_dad: '/icloud-2/dad',
  a_ming_old: '/icloud/ming-old',
}

/** An account back in the older layout (as before the upgrade). */
function olderLayout(account: MockAccount) {
  const d = account.detail
  if (!d.accountFolder) return
  d.backupPath = olderPaths[account.id] ?? `/icloud/${account.id}`
  d.accountFolder = null
  d.customFolder = false
}

/** Ming's account in the older layout, moving to its account folder after the upgrade. */
function upgradeMove(db: MockDb): MockAccount | undefined {
  const account = ming(db)
  if (!account) return undefined
  olderLayout(account)
  const to = ownersDefault(db, account)
  if (!to) return undefined
  startMove(db, account, {
    cause: 'upgrade',
    to,
    custom: false,
    olderFiles: `${account.detail.backupPath}-files`,
    now: Date.now(),
  })
  return account
}
