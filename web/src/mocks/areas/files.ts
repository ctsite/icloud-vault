/**
 * Mock handlers: files, the backup of iCloud Drive (docs/api/files.md). The
 * drives a user sees, their folders, items, previews and contents,
 * archives, removing from the vault, the files' own trash, what left iCloud,
 * search, and each account's files settings with the estimate the first
 * turning on asks for.
 *
 * Who sees an account's files: its owner and its viewers given the files
 * too. Everything else answers as if the item did not exist (404).
 * Removing, restoring and clearing are for the owner; the settings for the
 * owner and administrators.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockAccount, MockDb, MockUser } from '../db'
import { publish } from '../events'
import { defaultFilesFolder, filesFolderFor, folderBusy } from '../folders'
import { areaState, type MockKit } from '../kit'
import { samplePdf } from '../files/pdf'
import { hash, random } from '../library/generate'
import { byteRange, canMakeClips, clipFor } from '../library/video'
import { zip } from '../library/zip'

import { startRun } from './accounts'
import {
  day,
  everyFolder,
  firstListing,
  rootIdOf,
  seedDrives,
  type MockDrive,
  type MockFileNode,
  type TrashMark,
} from './files-data'

import {
  accountMessages,
  filesAuditMessages,
  folderMessages,
  filesErrorMessages,
  linkMessages,
  type AccountFiles,
  type Crumb,
  type DriveLocation,
  type DriveState,
  type FileDetail,
  type FileItem,
  type FileLeftRow,
  type FileLocations,
  type FilePreviewKind,
  type FileRemovePreview,
  type FilesEstimate,
  type FilesProgress,
  type FilesSelection,
  type FilesSelectionUpdate,
  type FilesSettings,
  type FilesUpdate,
  type FileTrashRow,
  type FolderPage,
  type VaultFiles,
  type ZipEstimate,
} from '@/api/types'

const hour = 3_600_000
const GB = 1_000_000_000

/** Over this many files or bytes an archive asks first. */
export const zipConfirmFiles = 1_000
export const zipConfirmBytes = 2 * GB

interface Override {
  trash?: TrashMark
  purged?: true
}

/** What the mock keeps about a drive besides its seed. */
type DriveState2 = MockDrive & {
  enabledAt?: number | null
  /** Mirror mode held files for a decision. */
  held?: { count: number; at: number } | null
}

export interface FilesState {
  drives: Record<string, DriveState2>
  nodes: Record<string, MockFileNode>
  /** What changed about a virtual file (a big folder's), by id. */
  virtual: Record<string, Override>
  /** Archives handed out: token → the ids and who asked. */
  archives: Record<string, { ids: string[]; userId: string; expires: number; filename: string }>
  /** Answers the estimate gives: `busy` for iCloud throttling (a tweak). */
  estimate: 'ok' | 'busy'
  seq: number
}

export function filesState(db: MockDb): FilesState {
  return areaState(db, 'files', () => {
    const now = Date.now()
    const seeded = seedDrives(
      db.accounts.map((a) => ({ id: a.id, filesFolder: defaultFilesFolder(a) })),
      now,
    )
    return {
      drives: seeded.drives,
      nodes: Object.fromEntries(seeded.nodes.map((n) => [n.id, n])),
      virtual: {},
      archives: {},
      estimate: 'ok',
      seq: 0,
    }
  })
}

/** A drive, made (not turned on) for accounts added after the mock started. */
function driveOf(state: FilesState, account: MockAccount): DriveState2 {
  let drive = state.drives[account.id]
  if (!drive) {
    drive = {
      accountId: account.id,
      enabled: false,
      adp: false,
      folder: null,
      selection: everyFolder,
      fileViewers: [],
      firstSyncAt: null,
      lastSyncAt: null,
      firstRunId: null,
      rootId: null,
    }
    state.drives[account.id] = drive
  }
  return drive
}

// ——— who may do what ———

function isAdmin(user: MockUser): boolean {
  return user.role === 'admin' || user.role === 'super_admin'
}

/** The account's files: its owner and its viewers with files (administrators only manage). */
export function seesFiles(db: MockDb, user: MockUser, account: MockAccount): boolean {
  if (account.ownerId === user.id) return true
  const drive = filesState(db).drives[account.id]
  return account.viewerIds.includes(user.id) && !!drive?.fileViewers.includes(user.id)
}

/** May change the files settings: the owner and administrators. */
function mayManage(user: MockUser, account: MockAccount): boolean {
  return account.ownerId === user.id || isAdmin(user)
}

/** May remove, restore and clear: the owner only. */
function mayChange(user: MockUser, account: MockAccount): boolean {
  return account.ownerId === user.id
}

// ——— the tree ———

const imageKinds = new Set(['jpg', 'jpeg', 'png', 'gif', 'webp', 'heic', 'heif'])
const videoKinds = new Set(['mov', 'mp4', 'm4v'])
const audioKinds = new Set(['m4a', 'mp3', 'wav', 'aac'])
const textKinds = new Set(['txt', 'md', 'csv', 'json', 'log'])

const contentTypes: Record<string, string> = {
  pdf: 'application/pdf',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  png: 'image/png',
  gif: 'image/gif',
  heic: 'image/heic',
  mov: 'video/quicktime',
  mp4: 'video/mp4',
  m4a: 'audio/mp4',
  txt: 'text/plain',
  log: 'text/plain',
  md: 'text/markdown',
  zip: 'application/zip',
  pages: 'application/vnd.apple.pages',
  numbers: 'application/vnd.apple.numbers',
  key: 'application/vnd.apple.keynote',
}

function extensionOf(name: string): string | null {
  const dot = name.lastIndexOf('.')
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : null
}

function onNas(node: MockFileNode): boolean {
  return node.kind === 'file' && (node.state === 'verified' || node.state === 'downloaded')
}

function previewOf(node: MockFileNode): FilePreviewKind {
  if (!onNas(node)) return 'none'
  const ext = extensionOf(node.name) ?? ''
  if (ext === 'pdf') return 'pdf'
  if (imageKinds.has(ext)) return 'image'
  if (videoKinds.has(ext)) return 'video'
  if (audioKinds.has(ext)) return 'audio'
  if (textKinds.has(ext)) return 'text'
  return 'none'
}

const virtualId = /^fv_(.+)_(\d+)$/

function virtualChild(state: FilesState, parent: MockFileNode, index: number): MockFileNode | null {
  const bulk = parent.bulk
  if (!bulk || index < 0 || index >= bulk.count) return null
  const id = `fv_${parent.id}_${index}`
  const override = state.virtual[id]
  if (override?.purged) return null
  const r = random(hash(id))
  const size = Math.round(bulk.bytes * (0.8 + r() * 0.4))
  const modified = bulk.newest - Math.round(index * 0.37 * day) - Math.round(r() * hour)
  return {
    id,
    accountId: parent.accountId,
    parentId: parent.id,
    kind: 'file',
    name: `${bulk.stem} ${String(index + 1).padStart(4, '0')}.${bulk.extension}`,
    size,
    modified,
    created: modified - day,
    appFolder: false,
    state: 'verified',
    leftAt: null,
    trash: override?.trash ?? null,
    versions: [],
  }
}

function nodeOf(state: FilesState, id: string): MockFileNode | null {
  const node = state.nodes[id]
  if (node) return node
  const match = virtualId.exec(id)
  if (!match) return null
  const parent = state.nodes[match[1] ?? '']
  return parent ? virtualChild(state, parent, Number(match[2])) : null
}

/** The node, or an ancestor, is in the trash. */
function inTrash(state: FilesState, node: MockFileNode): boolean {
  let current: MockFileNode | null = node
  while (current) {
    if (current.trash) return true
    current = current.parentId ? nodeOf(state, current.parentId) : null
  }
  return false
}

/** The items directly in a folder (null: the top level of `accountId`), the trash left out. */
function childrenOf(state: FilesState, accountId: string, folderId: string | null): MockFileNode[] {
  const out = Object.values(state.nodes).filter(
    (n) => n.accountId === accountId && n.parentId === folderId && !n.trash,
  )
  const parent = folderId ? state.nodes[folderId] : null
  if (parent?.bulk) {
    for (let i = 0; i < parent.bulk.count; i += 1) {
      const child = virtualChild(state, parent, i)
      if (child && !child.trash) out.push(child)
    }
  }
  return out
}

/** Files and folders inside, at any depth, the trash left out. */
function totalsOf(
  state: FilesState,
  node: MockFileNode,
): { files: number; folders: number; bytes: number; vaultOnly: number; missing: number } {
  if (node.kind === 'file') {
    return {
      files: 1,
      folders: 0,
      bytes: node.size ?? 0,
      vaultOnly: node.leftAt ? 1 : 0,
      missing: onNas(node) ? 0 : 1,
    }
  }
  const sum = { files: 0, folders: 1, bytes: 0, vaultOnly: 0, missing: 0 }
  for (const child of childrenOf(state, node.accountId, node.id)) {
    const t = totalsOf(state, child)
    sum.files += t.files
    sum.folders += t.folders
    sum.bytes += t.bytes
    sum.vaultOnly += t.vaultOnly
    sum.missing += t.missing
  }
  return sum
}

/** The folders above a node, top level first (the top level named after the account). */
function crumbsOf(state: FilesState, account: MockAccount, parentId: string | null): Crumb[] {
  const out: Crumb[] = []
  let id = parentId
  while (id) {
    const node = nodeOf(state, id)
    if (!node) break
    out.unshift({ id: node.id, name: node.name })
    id = node.parentId
  }
  out.unshift({ id: rootIdOf(account.id), name: account.name })
  return out
}

function driveState(db: MockDb, drive: MockDrive): DriveState {
  const account = db.accounts.find((a) => a.id === drive.accountId)
  if (!drive.enabled) return 'off'
  if (drive.adp) return 'unavailable'
  if (drive.firstSyncAt === null) return 'first_sync'
  if (account?.status === 'needs_reauth') return 'needs_reauth'
  return 'ok'
}

/**
 * The first sync ends with the run that read the drive: every file is then
 * on the NAS. Checked whenever the drive is read, as the run ends on its own.
 */
function settle(db: MockDb, state: FilesState): void {
  for (const drive of Object.values(state.drives)) {
    if (!drive.enabled || drive.firstSyncAt !== null) continue
    const account = db.accounts.find((a) => a.id === drive.accountId)
    if (!account || account.detail.run) continue
    const since = drive.enabledAt ?? 0
    const ran = account.detail.runs.find((r) => r.startedAt >= since && r.status === 'succeeded')
    if (!ran) continue
    const now = Date.now()
    for (const node of Object.values(state.nodes)) {
      if (node.accountId === drive.accountId && node.state === 'pending') node.state = 'verified'
    }
    drive.firstSyncAt = ran.finishedAt ?? now
    drive.lastSyncAt = drive.firstSyncAt
    drive.firstRunId = null
    publishChange(db, account, 'synced')
  }
}

// ——— bodies ———

function itemBody(kit: MockKit, state: FilesState, node: MockFileNode): FileItem {
  const extension = node.kind === 'file' ? extensionOf(node.name) : null
  const preview = previewOf(node)
  const thumbable = onNas(node) && (preview === 'image' || preview === 'video' || preview === 'pdf')
  return {
    id: node.id,
    accountId: node.accountId,
    kind: node.kind,
    name: node.name,
    extension,
    contentType: extension ? (contentTypes[extension] ?? 'application/octet-stream') : null,
    appFolder: node.appFolder,
    size: node.kind === 'file' ? node.size : null,
    itemCount: node.kind === 'folder' ? childrenOf(state, node.accountId, node.id).length : null,
    modifiedAt: kit.iso(node.modified),
    createdAt: kit.iso(node.created),
    inIcloud: node.leftAt === null,
    state: node.state,
    preview,
    thumb: thumbable
      ? { url: `/api/v1/files/items/${encodeURIComponent(node.id)}/thumb?v=1` }
      : null,
  }
}

function rootItem(
  kit: MockKit,
  state: FilesState,
  account: MockAccount,
  drive: MockDrive,
): FileItem {
  return {
    id: rootIdOf(account.id),
    accountId: account.id,
    kind: 'folder',
    name: account.name,
    extension: null,
    contentType: null,
    appFolder: false,
    size: null,
    itemCount: childrenOf(state, account.id, null).length,
    modifiedAt: kit.iso(drive.lastSyncAt),
    createdAt: null,
    inIcloud: true,
    state: 'ready',
    preview: 'none',
    thumb: null,
  }
}

const collator = new Intl.Collator('en', { numeric: true, sensitivity: 'base' })

function sorted(nodes: MockFileNode[], sort: string, order: string): MockFileNode[] {
  const dir = order === 'desc' ? -1 : 1
  const byName = (a: MockFileNode, b: MockFileNode) => collator.compare(a.name, b.name)
  const compare = (a: MockFileNode, b: MockFileNode): number => {
    if (a.kind !== b.kind) return a.kind === 'folder' ? -1 : 1
    let c = 0
    if (sort === 'modified') c = a.modified - b.modified
    else if (sort === 'size') c = (a.size ?? 0) - (b.size ?? 0)
    else if (sort === 'kind') {
      c = collator.compare(extensionOf(a.name) ?? '', extensionOf(b.name) ?? '')
    }
    if (c === 0) c = byName(a, b)
    return c * dir
  }
  return [...nodes].sort(compare)
}

/** `after` cursors are offsets (`o<n>`); null for an unknown one. */
function offsetOf(after: string | null): number | null {
  if (after === null) return 0
  const match = /^o(\d+)$/.exec(after)
  return match ? Number(match[1]) : null
}

function limitOf(params: URLSearchParams, fallback: number, max: number): number | null {
  const raw = params.get('limit')
  if (raw === null) return fallback
  const n = Number(raw)
  return Number.isInteger(n) && n >= 1 && n <= max ? n : null
}

function accountsParam(params: URLSearchParams): string[] | null {
  const raw = params.get('accounts')
  return raw ? raw.split(',').filter(Boolean) : null
}

function publishChange(db: MockDb, account: MockAccount, reason: string): void {
  for (const user of db.users) {
    if (seesFiles(db, user, account)) {
      publish('files.changed', { accountId: account.id, reason }, { userId: user.id })
    }
  }
}

/** Deletes a row from the NAS: the node and everything in it (rows of their own stay). */
function purge(state: FilesState, node: MockFileNode) {
  if (!state.nodes[node.id]) {
    state.virtual[node.id] = { purged: true }
    return
  }
  const gone = new Set([node.id])
  let grew = true
  while (grew) {
    grew = false
    for (const n of Object.values(state.nodes)) {
      if (n.parentId && gone.has(n.parentId) && !gone.has(n.id) && !n.trash) {
        gone.add(n.id)
        grew = true
      }
    }
  }
  state.nodes = Object.fromEntries(Object.entries(state.nodes).filter(([id]) => !gone.has(id)))
}

// ——— what other areas carry ———

/** `files` and `fileViewers` of an account's summary and detail. */
export function accountFiles(
  db: MockDb,
  user: MockUser,
  account: MockAccount,
): { files: AccountFiles | null; fileViewers: string[] } {
  const state = filesState(db)
  settle(db, state)
  const drive = driveOf(state, account)
  const fileViewers = drive.fileViewers.filter((id) => account.viewerIds.includes(id))
  if (!seesFiles(db, user, account)) return { files: null, fileViewers }
  const figures = driveFigures(state, account.id)
  return {
    files: {
      enabled: drive.enabled,
      state: driveState(db, drive),
      fileCount: figures.files,
      bytes: figures.bytes,
      onlyInVaultCount: figures.onlyInVault,
      heldAt: drive.held ? new Date(drive.held.at).toISOString() : null,
    },
    fileViewers,
  }
}

/** The files progress of a run in progress, for those who see the account's files. */
export function filesProgress(
  db: MockDb,
  user: MockUser,
  account: MockAccount,
  sync: { done: number; total: number | null } | null,
): FilesProgress | null {
  if (!sync || !seesFiles(db, user, account)) return null
  const state = filesState(db)
  const drive = state.drives[account.id]
  if (!drive?.enabled || drive.adp) return null
  const pending = Object.values(state.nodes).filter(
    (n) => n.accountId === account.id && n.kind === 'file',
  )
  const waiting = drive.firstSyncAt === null ? pending.filter((n) => n.state === 'pending') : []
  const total = waiting.length > 0 ? 8_930 : 12
  const bytesTotal = waiting.length > 0 ? 86 * GB : 48_000_000
  const share = sync.total ? Math.min(1, sync.done / sync.total) : 0
  return {
    done: Math.round(total * share),
    total,
    bytesDone: Math.round(bytesTotal * share),
    bytesTotal,
  }
}

/** Whether a viewer sees the files too, and to set it (`files` undefined: leave as it is). */
export function setFileViewer(
  db: MockDb,
  account: MockAccount,
  userId: string,
  files: boolean | undefined,
): 'granted' | 'revoked' | null {
  if (files === undefined) return null
  const drive = driveOf(filesState(db), account)
  const had = drive.fileViewers.includes(userId)
  if (files && !had) {
    drive.fileViewers.push(userId)
    return 'granted'
  }
  if (!files && had) {
    drive.fileViewers = drive.fileViewers.filter((id) => id !== userId)
    return 'revoked'
  }
  return null
}

/** The files' part of a finished run, for those who see the account's files (null otherwise). */
export function runFileCounts(
  db: MockDb,
  user: MockUser,
  account: MockAccount,
  runId: string,
): { added: number; updated: number; leftIcloud: number; failed: number } | null {
  const drive = filesState(db).drives[account.id]
  if (!drive?.enabled || drive.adp || !seesFiles(db, user, account)) return null
  const r = random(hash(runId))
  return {
    added: Math.floor(r() * 14),
    updated: Math.floor(r() * 4),
    leftIcloud: r() < 0.3 ? 1 : 0,
    failed: 0,
  }
}

/** Whether a viewer of the account sees its files. */
export function viewerSeesFiles(db: MockDb, account: MockAccount, userId: string): boolean {
  return !!filesState(db).drives[account.id]?.fileViewers.includes(userId)
}

function driveFigures(state: FilesState, accountId: string) {
  let files = 0
  let bytes = 0
  let onlyInVault = 0
  let onlyInVaultBytes = 0
  let trash = 0
  for (const node of Object.values(state.nodes)) {
    if (node.accountId !== accountId) continue
    if (node.trash) trash += 1
    if (inTrash(state, node)) continue
    if (node.kind === 'file') {
      files += 1
      bytes += node.size ?? 0
      if (node.leftAt) {
        onlyInVault += 1
        onlyInVaultBytes += node.size ?? 0
      }
    } else if (node.bulk) {
      const kids = childrenOf(state, accountId, node.id).filter((n) => !state.nodes[n.id])
      files += kids.length
      for (const kid of kids) bytes += kid.size ?? 0
    }
  }
  for (const [id, override] of Object.entries(state.virtual)) {
    const node = override.trash ? nodeOf(state, id) : null
    if (node?.accountId === accountId) trash += 1
  }
  return { files, bytes, onlyInVault, onlyInVaultBytes, trash }
}

/** The vault summary's files: the user's own accounts. */
export function vaultFiles(db: MockDb, user: MockUser): VaultFiles {
  const state = filesState(db)
  const sum: VaultFiles = { onlyInVaultCount: 0, onlyInVaultBytes: 0, trashCount: 0 }
  for (const account of db.accounts) {
    if (account.ownerId !== user.id) continue
    const figures = driveFigures(state, account.id)
    sum.onlyInVaultCount += figures.onlyInVault
    sum.onlyInVaultBytes += figures.onlyInVaultBytes
    sum.trashCount += figures.trash
  }
  return sum
}

/** The bytes of an account's files folder on the NAS (0 while never turned on). */
export function filesBytes(db: MockDb, account: MockAccount): number {
  const state = filesState(db)
  const drive = state.drives[account.id]
  if (!drive?.folder) return 0
  return driveFigures(state, account.id).bytes
}

/** The files folder of an account: the account folder's `files/`, or the older layout's own once set. */
export function filesFolderOf(db: MockDb, account: MockAccount): string | null {
  return filesFolderFor(account, filesState(db).drives[account.id]?.folder ?? null)
}

/** The older layout's files folder, once set (null with an account folder). */
export function olderFilesFolder(db: MockDb, account: MockAccount): string | null {
  if (account.detail.accountFolder) return null
  return filesState(db).drives[account.id]?.folder ?? null
}

/** Files and folders matching every word of `q`, newest first, of the drives the user sees. */
export function searchFiles(
  db: MockDb,
  user: MockUser,
  q: string,
  accounts: string[] | null,
): { node: MockFileNode; account: MockAccount }[] {
  const words = q
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .map((w) => w.normalize('NFD').replace(/\p{M}/gu, ''))
  if (words.length === 0) return []
  const state = filesState(db)
  const out: { node: MockFileNode; account: MockAccount }[] = []
  for (const account of db.accounts) {
    if (accounts && !accounts.includes(account.id)) continue
    if (!seesFiles(db, user, account)) continue
    const drive = state.drives[account.id]
    if (!drive?.enabled) continue
    for (const node of Object.values(state.nodes)) {
      if (node.accountId !== account.id || inTrash(state, node)) continue
      const names = [
        node.name,
        ...crumbsOf(state, account, node.parentId)
          .slice(1)
          .map((c) => c.name),
      ]
      const nameWords = names
        .join(' ')
        .toLowerCase()
        .normalize('NFD')
        .replace(/\p{M}/gu, '')
        .split(/[^\p{L}\p{N}]+/u)
        .filter(Boolean)
      if (words.every((w) => nameWords.some((n) => n.startsWith(w)))) out.push({ node, account })
    }
  }
  return out.sort((a, b) => b.node.modified - a.node.modified)
}

/** Files suggestions for the search box: up to five. */
export function fileSuggestions(db: MockDb, user: MockUser, q: string, accounts: string[] | null) {
  const state = filesState(db)
  return searchFiles(db, user, q, accounts)
    .slice(0, 5)
    .map(({ node, account }) => ({
      id: node.id,
      accountId: account.id,
      name: node.name,
      kind: node.kind,
      path: crumbsOf(state, account, node.parentId).map((c) => c.name),
      size: node.kind === 'file' ? node.size : null,
    }))
}

// ——— pictures and contents ———

const pictures = new Map<string, Promise<ArrayBuffer>>()

/** A JPEG for an image or a video (a landscape) or a document's page (lines on white). */
function picture(id: string, kind: 'photo' | 'page', w: number): Promise<ArrayBuffer> {
  const key = `${id}:${kind}:${w}`
  let made = pictures.get(key)
  if (!made) {
    const h = kind === 'page' ? Math.round(w * 1.3) : Math.round((w * 3) / 4)
    const canvas = new OffscreenCanvas(w, h)
    const context = canvas.getContext('2d')
    if (context) {
      const r = random(hash(id))
      if (kind === 'page') {
        context.fillStyle = '#ffffff'
        context.fillRect(0, 0, w, h)
        context.fillStyle = '#2b3437'
        context.fillRect(w * 0.12, h * 0.08, w * 0.5, h * 0.035)
        context.fillStyle = '#c9d0d2'
        for (let i = 0; i < 16; i += 1) {
          const y = h * (0.18 + i * 0.045)
          context.fillRect(w * 0.12, y, w * (i % 5 === 4 ? 0.45 : 0.76), Math.max(1, h * 0.008))
        }
      } else {
        const hue = Math.round(r() * 360)
        const sky = context.createLinearGradient(0, 0, 0, h)
        sky.addColorStop(0, `hsl(${hue} 45% 60%)`)
        sky.addColorStop(1, '#1d2a2e')
        context.fillStyle = sky
        context.fillRect(0, 0, w, h)
        context.fillStyle = 'rgba(246, 231, 200, 0.85)'
        context.beginPath()
        context.arc(w * (0.2 + r() * 0.6), h * 0.3, h * 0.1, 0, Math.PI * 2)
        context.fill()
        context.fillStyle = 'rgba(0, 0, 0, 0.35)'
        context.beginPath()
        context.moveTo(0, h)
        for (let i = 0; i <= 5; i += 1) context.lineTo((i / 5) * w, h * (0.68 + 0.1 * r()))
        context.lineTo(w, h)
        context.fill()
      }
    }
    made = canvas.convertToBlob({ type: 'image/jpeg', quality: 0.82 }).then((b) => b.arrayBuffer())
    pictures.set(key, made)
  }
  return made
}

const sampleText = `Things to prepare for the tax return

- Withholding slips (employer, bank interest)
- Medical receipts: the dentist this year
- Mortgage interest statement, sent by the bank in March
- Insurance premium receipt
- Donation receipts: two

5/12 Tried it on the phone first; itemised is more.
5/28 Filed. The receipt is saved as a PDF in the same folder.
`

function textOf(node: MockFileNode): { text: string; truncated: boolean } {
  if (node.name.endsWith('.log')) {
    const lines: string[] = []
    for (let i = 0; i < 400; i += 1) {
      lines.push(
        `2026-11-2${i % 7} 03:${String(i % 60).padStart(2, '0')}:12 INFO request ${i} done`,
      )
    }
    return { text: lines.join('\n'), truncated: true }
  }
  if (node.name === 'Notes.txt') return { text: sampleText, truncated: false }
  return { text: `${node.name}\n\nA plain text note kept in iCloud Drive.\n`, truncated: false }
}

function pagesOf(node: MockFileNode): number {
  return 2 + (hash(node.id) % 12)
}

const forever = 'private, max-age=31536000, immutable'

function attachment(name: string): string {
  return `attachment; filename="${name.replace(/[^\x20-\x7e]/g, '_').replace(/"/g, '')}"; filename*=UTF-8''${encodeURIComponent(name)}`
}

/** A file's content as the mock keeps it: small stand-ins of the right kind. */
async function contentOf(node: MockFileNode): Promise<Uint8Array<ArrayBuffer>> {
  const preview = previewOf(node)
  if (preview === 'pdf') return samplePdf(node.name.replace(/\.pdf$/i, ''), pagesOf(node))
  if (preview === 'text') return new TextEncoder().encode(textOf(node).text)
  if (preview === 'image' && typeof OffscreenCanvas !== 'undefined') {
    return new Uint8Array(await picture(node.id, 'photo', 1200))
  }
  return new TextEncoder().encode(`${node.name}: stand-in content of the mock.\n`)
}

// ——— handlers ———

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit
  const notFound = () => kit.problem(404, 'not_found')

  /** The signed-in user and the files state, settled. */
  function session() {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    const state = filesState(db)
    settle(db, state)
    return { db, user, state }
  }

  /** A node the user sees, not in the trash; or null. */
  function visible(db: MockDb, user: MockUser, state: FilesState, id: string) {
    const node = nodeOf(state, id)
    if (!node) return null
    const account = db.accounts.find((a) => a.id === node.accountId)
    if (!account || !seesFiles(db, user, account)) return null
    if (!state.drives[account.id]?.enabled && !state.drives[account.id]?.folder) return null
    return { node, account }
  }

  /** A folder by id: a drive's top level (its root id) or a folder node. */
  function folderOf(db: MockDb, user: MockUser, state: FilesState, id: string) {
    const root = /^fr_(.+)$/.exec(id)
    if (root) {
      const account = db.accounts.find((a) => rootIdOf(a.id) === id)
      if (!account || !seesFiles(db, user, account)) return null
      const drive = state.drives[account.id]
      if (!drive?.rootId) return null
      return { account, node: null as MockFileNode | null, drive }
    }
    const found = visible(db, user, state, id)
    if (found?.node.kind !== 'folder' || inTrash(state, found.node)) return null
    return { account: found.account, node: found.node, drive: driveOf(state, found.account) }
  }

  function detailBody(
    db: MockDb,
    user: MockUser,
    state: FilesState,
    node: MockFileNode,
    account: MockAccount,
  ): FileDetail {
    const drive = driveOf(state, account)
    const item = itemBody(kit, state, node)
    const path = crumbsOf(state, account, node.parentId)
    const trashedBy = node.trash?.byId ? db.users.find((u) => u.id === node.trash?.byId) : null
    const relative = [...path.slice(1).map((c) => c.name), node.name].join('/')
    const url = (part: string) => `/api/v1/files/items/${encodeURIComponent(node.id)}/${part}`
    const onDisk = onNas(node)
    const preview = item.preview
    return {
      ...item,
      path,
      account: { id: account.id, name: account.name },
      backupPath: drive.folder
        ? `${filesFolderFor(account, drive.folder) ?? drive.folder}/${relative}`
        : null,
      icloudState:
        node.leftAt === null
          ? 'present'
          : node.leftAt > Date.now() - 30 * day
            ? 'recently_deleted'
            : 'gone',
      leftIcloudAt: kit.iso(node.leftAt),
      icloudExpiresAt:
        node.leftAt !== null && node.leftAt > Date.now() - 30 * day
          ? new Date(node.leftAt + 30 * day).toISOString()
          : null,
      checksum: onDisk ? (node.state === 'verified' ? 'matched' : 'unchecked') : null,
      sha256: onDisk ? hash(node.id).toString(16).padStart(8, '0').repeat(8) : null,
      trashedAt: kit.iso(node.trash?.at ?? null),
      trashedBy: trashedBy ? kit.summary(trashedBy) : null,
      purgeAt: kit.iso(node.trash?.purgeAt ?? null),
      versions: node.versions.map((v) => ({
        id: v.id,
        size: v.size,
        modifiedAt: kit.iso(v.modified),
        replacedAt: new Date(v.replaced).toISOString(),
        purgeAt: new Date(v.replaced + 30 * day).toISOString(),
        url: url(`versions/${v.id}`),
      })),
      contentUrl: onDisk ? `${url('content')}?v=1` : null,
      viewUrl:
        onDisk &&
        (preview === 'image' || preview === 'pdf' || preview === 'video' || preview === 'audio')
          ? `${url('view')}?v=1`
          : null,
      textUrl: onDisk && preview === 'text' ? url('text') : null,
      canRemove: mayChange(user, account),
    }
  }

  async function readIds(request: Request, max: number): Promise<string[] | null> {
    const body = await kit.readJson<{ ids: string[] }>(request)
    const ids = Array.isArray(body.ids) ? body.ids.map(String) : []
    return ids.length === 0 || ids.length > max ? null : [...new Set(ids)]
  }

  /** The named items, if the user sees every one; else the error to answer. */
  function namedItems(db: MockDb, user: MockUser, state: FilesState, ids: string[]) {
    const out: { node: MockFileNode; account: MockAccount }[] = []
    for (const id of ids) {
      const found = visible(db, user, state, id)
      if (!found || inTrash(state, found.node)) return null
      out.push(found)
    }
    return out
  }

  function estimateOf(state: FilesState, items: { node: MockFileNode }[]): ZipEstimate {
    const sum = { files: 0, folders: 0, bytes: 0, missing: 0 }
    for (const { node } of items) {
      const t = totalsOf(state, node)
      sum.files += t.files - t.missing
      sum.folders += t.folders
      sum.bytes += t.bytes
      sum.missing += t.missing
    }
    return {
      ...sum,
      confirmRequired: sum.files > zipConfirmFiles || sum.bytes > zipConfirmBytes,
    }
  }

  function markTrash(state: FilesState, node: MockFileNode, mark: TrashMark | undefined) {
    if (state.nodes[node.id]) {
      const stored = state.nodes[node.id]
      if (stored) stored.trash = mark ?? null
    } else {
      const override = state.virtual[node.id] ?? {}
      if (mark) override.trash = mark
      else delete override.trash
      state.virtual[node.id] = override
    }
  }

  function trashRows(db: MockDb, user: MockUser, state: FilesState, accounts: string[] | null) {
    const rows: { node: MockFileNode; account: MockAccount }[] = []
    const candidates = [
      ...Object.values(state.nodes).filter((n) => n.trash),
      ...Object.keys(state.virtual)
        .map((id) => (state.virtual[id]?.trash ? nodeOf(state, id) : null))
        .filter((n): n is MockFileNode => !!n),
    ]
    for (const node of candidates) {
      const account = db.accounts.find((a) => a.id === node.accountId)
      if (!account || !seesFiles(db, user, account)) continue
      if (accounts && !accounts.includes(account.id)) continue
      rows.push({ node, account })
    }
    return rows.sort((a, b) => (b.node.trash?.at ?? 0) - (a.node.trash?.at ?? 0))
  }

  function trashRowBody(
    db: MockDb,
    state: FilesState,
    node: MockFileNode,
    account: MockAccount,
  ): FileTrashRow {
    const mark = node.trash
    if (!mark) throw new Error('mock: a trash row without its mark')
    const by = mark.byId ? db.users.find((u) => u.id === mark.byId) : null
    // Totals of what is inside, as if it were not in the trash.
    const inside = node.kind === 'folder' ? totalsInside(state, node) : null
    return {
      ...itemBody(kit, state, node),
      itemCount: node.kind === 'folder' ? (inside?.direct ?? 0) : null,
      originalPath: [{ id: rootIdOf(account.id), name: account.name }, ...mark.path],
      trashedAt: new Date(mark.at).toISOString(),
      trashedBy: by ? kit.summary(by) : null,
      purgeAt: new Date(mark.purgeAt).toISOString(),
      nested: inside?.nested ?? 0,
      bytes: inside ? inside.bytes : (node.size ?? 0),
    }
  }

  /** What a removed folder holds. */
  function totalsInside(state: FilesState, folder: MockFileNode) {
    const saved = folder.trash
    const stored = state.nodes[folder.id]
    if (stored) stored.trash = null
    const t = totalsOf(state, folder)
    const direct = childrenOf(state, folder.accountId, folder.id).length
    if (stored) stored.trash = saved
    return { nested: t.files + t.folders - 1, bytes: t.bytes, direct }
  }

  function leftRows(
    db: MockDb,
    user: MockUser,
    state: FilesState,
    accounts: string[] | null,
    days: number,
  ) {
    const since = Date.now() - days * day
    const rows: { node: MockFileNode; account: MockAccount }[] = []
    for (const node of Object.values(state.nodes)) {
      if (node.leftAt === null || node.leftAt < since || inTrash(state, node)) continue
      // A folder that left with its content is one row.
      const parent = node.parentId ? state.nodes[node.parentId] : null
      if (parent?.leftAt) continue
      const account = db.accounts.find((a) => a.id === node.accountId)
      if (!account || !seesFiles(db, user, account)) continue
      if (accounts && !accounts.includes(account.id)) continue
      rows.push({ node, account })
    }
    return rows.sort((a, b) => (b.node.leftAt ?? 0) - (a.node.leftAt ?? 0))
  }

  function locationsBody(db: MockDb, user: MockUser, state: FilesState): FileLocations {
    const drives: DriveLocation[] = []
    for (const account of db.accounts) {
      if (!seesFiles(db, user, account)) continue
      const drive = driveOf(state, account)
      const owner = db.users.find((u) => u.id === account.ownerId)
      const figures = driveFigures(state, account.id)
      drives.push({
        accountId: account.id,
        name: account.name,
        owner: owner ? kit.summary(owner) : null,
        state: driveState(db, drive),
        rootId: drive.enabled || drive.folder ? drive.rootId : null,
        fileCount: figures.files,
        bytes: figures.bytes,
        canManage: mayManage(user, account),
      })
    }
    drives.sort((a, b) => collator.compare(a.name, b.name))
    return {
      drives,
      leftIcloud: { count: leftRows(db, user, state, null, 30).length },
      trash: { count: trashRows(db, user, state, null).length },
    }
  }

  function settingsBody(
    db: MockDb,
    user: MockUser,
    state: FilesState,
    account: MockAccount,
  ): FilesSettings {
    const drive = driveOf(state, account)
    const figures = driveFigures(state, account.id)
    return {
      enabled: drive.enabled,
      state: driveState(db, drive),
      folder: filesFolderFor(account, drive.folder),
      defaultFolder: defaultFilesFolder(account),
      folderFixed: !!account.detail.accountFolder,
      selection: drive.selection,
      figures: {
        files: figures.files,
        bytes: figures.bytes,
        onlyInVault: figures.onlyInVault,
        onlyInVaultBytes: figures.onlyInVaultBytes,
        trash: figures.trash,
      },
      lastSyncAt: kit.iso(drive.lastSyncAt),
      firstSyncAt: kit.iso(drive.firstSyncAt),
      canManage: mayManage(user, account),
      held: drive.held
        ? { count: drive.held.count, heldAt: new Date(drive.held.at).toISOString() }
        : null,
    }
  }

  function estimateBody(
    db: MockDb,
    user: MockUser,
    account: MockAccount,
    drive: MockDrive,
  ): FilesEstimate {
    const now = Date.now()
    const listing = firstListing(account.id, now)
    const scratch: FilesState = {
      drives: {},
      nodes: Object.fromEntries(listing.map((n) => [n.id, n])),
      virtual: {},
      archives: {},
      estimate: 'ok',
      seq: 0,
    }
    const tops = listing.filter((n) => n.parentId === null)
    const folders = tops
      .filter((n) => n.kind === 'folder')
      .map((n) => {
        const t = totalsOf(scratch, n)
        return {
          key: n.name,
          name: n.name,
          appFolder: n.appFolder,
          items: t.files,
          // iCloud counts its previews too.
          bytes: Math.round(t.bytes * 1.04),
        }
      })
      .sort((a, b) => collator.compare(a.name, b.name))
    const loose = tops.filter((n) => n.kind === 'file')
    const looseBytes = loose.reduce((s, n) => s + (n.size ?? 0), 0)
    const folder = filesFolderFor(account, drive.folder) ?? defaultFilesFolder(account)
    const root = db.roots.find((r) => folder.startsWith(`${r.path}/`))
    // The folders' names are the account's files: those who manage without seeing them get the totals.
    const hidden = !seesFiles(db, user, account)
    return {
      foldersHidden: hidden,
      folders: hidden ? [] : folders,
      looseFiles: { count: loose.length, bytes: looseBytes },
      total: {
        items: folders.reduce((s, f) => s + f.items, loose.length),
        bytes: folders.reduce((s, f) => s + f.bytes, looseBytes),
      },
      approximate: true,
      freeBytes: root ? root.freeBytes : null,
    }
  }

  /** Checks a files folder: inside an allowed root, not overlapping another backup. */
  function folderProblem(db: MockDb, state: FilesState, account: MockAccount, folder: string) {
    const root = db.roots.find((r) => folder.startsWith(`${r.path}/`))
    const relative = root ? folder.slice(root.path.length + 1) : ''
    if (!root || !relative) {
      return { code: 'folder.outside_roots', message: linkMessages.folderOutsideRoots }
    }
    if (relative.split('/').some((part) => part.replace(/[. ]/g, '') === '')) {
      return { code: 'folder.name_invalid', message: linkMessages.folderNameInvalid }
    }
    const overlaps = (a: string, b: string) =>
      a === b || a.startsWith(`${b}/`) || b.startsWith(`${a}/`)
    const taken =
      db.accounts.some(
        (a) =>
          overlaps(a.detail.backupPath, folder) ||
          (!!a.detail.accountFolder && overlaps(a.detail.accountFolder, folder)),
      ) ||
      Object.values(state.drives).some(
        (d) => d.accountId !== account.id && d.folder !== null && overlaps(d.folder, folder),
      )
    if (taken) return { code: 'backup.in_use', message: linkMessages.folderInUse }
    return null
  }

  /** The account by id, for its files settings: 404 for those who neither see its files nor manage it. */
  function settingsAccount(params: Record<string, unknown>) {
    const { db, user, state } = session()
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    const account = db.accounts.find((a) => a.id === params.id)
    if (!account) return { error: notFound() }
    const manage = mayManage(user, account)
    if (!manage && !seesFiles(db, user, account)) return { error: notFound() }
    return { db, user, state, account, manage }
  }

  const tokenOf = (state: FilesState) => {
    state.seq += 1
    return `z${state.seq}${Math.round(Math.random() * 1e9).toString(36)}`
  }

  return [
    http.get(
      `${base}/files/locations`,
      route(() => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        return HttpResponse.json(locationsBody(db, user, state))
      }),
    ),

    http.get(
      `${base}/files/folders/:id`,
      route(({ params, request }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const found = folderOf(db, user, state, String(params.id))
        if (!found) return notFound()
        const url = new URL(request.url)
        const sort = url.searchParams.get('sort') ?? 'name'
        if (!['name', 'modified', 'size', 'kind'].includes(sort)) {
          return kit.problem(422, 'validation.failed')
        }
        const order =
          url.searchParams.get('order') ?? (sort === 'name' || sort === 'kind' ? 'asc' : 'desc')
        const offset = offsetOf(url.searchParams.get('after'))
        const limit = limitOf(url.searchParams, 200, 500)
        if (offset === null || limit === null) return notFound()
        const items = sorted(
          childrenOf(state, found.account.id, found.node?.id ?? null),
          sort,
          order,
        )
        if (offset > items.length) return notFound()
        const page = items.slice(offset, offset + limit)
        const folder = found.node
          ? {
              ...itemBody(kit, state, found.node),
              path: crumbsOf(state, found.account, found.node.parentId),
            }
          : { ...rootItem(kit, state, found.account, found.drive), path: [] }
        const body: FolderPage = {
          folder,
          items: page.map((n) => itemBody(kit, state, n)),
          next: offset + limit < items.length ? `o${offset + limit}` : null,
          total: items.length,
        }
        return HttpResponse.json(body)
      }),
    ),

    http.get(
      `${base}/files/items/:id`,
      route(({ params }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const found = visible(db, user, state, String(params.id))
        if (!found) return notFound()
        return HttpResponse.json(detailBody(db, user, state, found.node, found.account))
      }),
    ),

    http.get(
      `${base}/files/items/:id/content`,
      route(async ({ params }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const found = visible(db, user, state, String(params.id))
        if (!found || !onNas(found.node)) return notFound()
        const body = await contentOf(found.node)
        return new HttpResponse(body, {
          headers: {
            'Content-Type': 'application/octet-stream',
            'Content-Disposition': attachment(found.node.name),
            'Cache-Control': forever,
            'X-Content-Type-Options': 'nosniff',
          },
        })
      }),
    ),

    http.get(
      `${base}/files/items/:id/versions/:versionId`,
      route(async ({ params }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const found = visible(db, user, state, String(params.id))
        const version = found?.node.versions.find((v) => v.id === params.versionId)
        if (!found || !version) return notFound()
        return new HttpResponse(await contentOf(found.node), {
          headers: {
            'Content-Type': 'application/octet-stream',
            'Content-Disposition': attachment(found.node.name),
            'X-Content-Type-Options': 'nosniff',
          },
        })
      }),
    ),

    http.get(
      `${base}/files/items/:id/view`,
      route(async ({ params, request }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const found = visible(db, user, state, String(params.id))
        if (!found || !onNas(found.node)) return notFound()
        const preview = previewOf(found.node)
        const headers = { 'Cache-Control': forever, 'X-Content-Type-Options': 'nosniff' }
        if (preview === 'pdf') {
          return new HttpResponse(await contentOf(found.node), {
            headers: { ...headers, 'Content-Type': 'application/pdf' },
          })
        }
        if (preview === 'image') {
          return new HttpResponse(await picture(found.node.id, 'photo', 1600), {
            headers: { ...headers, 'Content-Type': 'image/jpeg' },
          })
        }
        if (preview === 'video' || preview === 'audio') {
          if (!canMakeClips()) return notFound()
          const clip = await clipFor(`file:${found.node.id}`, {
            width: 640,
            height: 360,
            durationMs: 6_000,
            color: '#2c4a6e',
            seed: hash(found.node.id),
          })
          const part = byteRange(clip, request.headers.get('range'))
          return new HttpResponse(part.body, {
            status: part.status,
            headers: { ...headers, 'Content-Type': 'video/webm', ...part.headers },
          })
        }
        return kit.problem(409, 'files.no_preview', {
          message: filesErrorMessages['files.no_preview'],
        })
      }),
    ),

    http.get(
      `${base}/files/items/:id/thumb`,
      route(async ({ params }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const found = visible(db, user, state, String(params.id))
        if (!found || !onNas(found.node)) return notFound()
        const preview = previewOf(found.node)
        if (preview !== 'image' && preview !== 'video' && preview !== 'pdf') return notFound()
        return new HttpResponse(
          await picture(found.node.id, preview === 'pdf' ? 'page' : 'photo', 320),
          { headers: { 'Content-Type': 'image/jpeg', 'Cache-Control': forever } },
        )
      }),
    ),

    http.get(
      `${base}/files/items/:id/text`,
      route(({ params }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const found = visible(db, user, state, String(params.id))
        if (!found || !onNas(found.node)) return notFound()
        if (previewOf(found.node) !== 'text') {
          return kit.problem(409, 'files.no_preview', {
            message: filesErrorMessages['files.no_preview'],
          })
        }
        const { text, truncated } = textOf(found.node)
        return HttpResponse.json(
          { text, truncated, size: found.node.size ?? text.length },
          { headers: { 'Cache-Control': 'private, no-cache' } },
        )
      }),
    ),

    http.post(
      `${base}/files/zip/estimate`,
      route(async ({ request }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const ids = await readIds(request, 1_000)
        if (!ids) return kit.problem(422, 'validation.failed')
        const items = namedItems(db, user, state, ids)
        if (!items) return notFound()
        return HttpResponse.json(estimateOf(state, items))
      }),
    ),

    http.post(
      `${base}/files/zip`,
      route(async ({ request }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const body = await kit.readJson<{ ids: string[]; confirm: boolean }>(request)
        const ids = Array.isArray(body.ids) ? [...new Set(body.ids.map(String))] : []
        if (ids.length === 0 || ids.length > 1_000) return kit.problem(422, 'validation.failed')
        const items = namedItems(db, user, state, ids)
        if (!items) return notFound()
        const estimate = estimateOf(state, items)
        if (estimate.confirmRequired && body.confirm !== true) {
          return kit.problem(409, 'files.zip_large', {
            message: filesErrorMessages['files.zip_large'],
            args: { count: estimate.files, sizeBytes: estimate.bytes },
          })
        }
        const first = items[0]
        const filename =
          items.length === 1 && first?.node.kind === 'folder'
            ? `${first.node.name}.zip`
            : `${first ? (crumbsOf(state, first.account, first.node.parentId).at(-1)?.name ?? 'Files') : 'Files'}.zip`
        const token = tokenOf(state)
        const expires = Date.now() + 10 * 60_000
        state.archives[token] = { ids, userId: user.id, expires, filename }
        return HttpResponse.json(
          {
            url: `/api/v1/files/zip/${token}`,
            filename,
            expiresAt: new Date(expires).toISOString(),
          },
          { status: 201 },
        )
      }),
    ),

    http.get(
      `${base}/files/zip/:token`,
      route(async ({ params }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const archive = state.archives[String(params.token)]
        if (archive?.userId !== user.id || archive.expires < Date.now()) {
          return notFound()
        }
        // A few small entries stand for the archive (the real one streams every file).
        const entries: { name: string; data: Uint8Array }[] = []
        const walk = async (node: MockFileNode, prefix: string) => {
          if (entries.length >= 40) return
          if (node.kind === 'file') {
            if (onNas(node)) {
              entries.push({ name: `${prefix}${node.name}`, data: await contentOf(node) })
            }
            return
          }
          for (const child of childrenOf(state, node.accountId, node.id).slice(0, 20)) {
            await walk(child, `${prefix}${node.name}/`)
          }
        }
        for (const id of archive.ids) {
          const found = visible(db, user, state, id)
          if (found && !inTrash(state, found.node)) await walk(found.node, '')
        }
        return new HttpResponse(zip(entries), {
          headers: {
            'Content-Type': 'application/zip',
            'Content-Disposition': attachment(archive.filename),
          },
        })
      }),
    ),

    http.post(
      `${base}/files/remove/preview`,
      route(async ({ request }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const ids = await readIds(request, 10_000)
        if (!ids) return kit.problem(422, 'validation.failed')
        const items = namedItems(db, user, state, ids)
        if (!items) return notFound()
        const body: FileRemovePreview = {
          items: items.length,
          folders: 0,
          nested: 0,
          bytes: 0,
          vaultOnly: 0,
          vaultOnlyNames: [],
        }
        for (const { node } of items) {
          const t = totalsOf(state, node)
          if (node.kind === 'folder') {
            body.folders += 1
            body.nested += t.files + t.folders - 1
          }
          body.bytes += t.bytes
          body.vaultOnly += t.vaultOnly
          if (node.kind === 'file' && node.leftAt && body.vaultOnlyNames.length < 3) {
            body.vaultOnlyNames.push(node.name)
          }
        }
        return HttpResponse.json(body)
      }),
    ),

    http.post(
      `${base}/files/remove`,
      route(async ({ request }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const ids = await readIds(request, 10_000)
        if (!ids) return kit.problem(422, 'validation.failed')
        const items = namedItems(db, user, state, ids)
        if (!items) return notFound()
        if (items.some(({ account }) => !mayChange(user, account))) {
          return kit.problem(403, 'files.remove_forbidden', {
            message: filesErrorMessages['files.remove_forbidden'],
          })
        }
        const now = Date.now()
        let nested = 0
        let vaultOnly = 0
        const byAccount = new Map<MockAccount, string[]>()
        for (const { node, account } of items) {
          const t = totalsOf(state, node)
          if (node.kind === 'folder') nested += t.files + t.folders - 1
          vaultOnly += t.vaultOnly
          const days = account.detail.policy.trashDays
          markTrash(state, node, {
            at: now,
            byId: user.id,
            purgeAt: now + days * day,
            path: crumbsOf(state, account, node.parentId).slice(1),
          })
          byAccount.set(account, [...(byAccount.get(account) ?? []), node.id])
        }
        for (const [account, list] of byAccount) {
          const one = list.length === 1
          kit.audit(db, {
            actor: user,
            action: 'files.trash',
            message: one ? filesAuditMessages.removedOne : filesAuditMessages.removed,
            args: { actor: user.displayName, count: list.length, account: account.name },
            accountId: account.id,
            targetType: 'account',
            targetId: account.id,
            detail: { count: list.length, reason: 'removed', items: list.slice(0, 100) },
          })
          publishChange(db, account, 'removed')
        }
        return HttpResponse.json({ removed: items.length, nested, vaultOnly })
      }),
    ),

    http.get(
      `${base}/files/trash`,
      route(({ request }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const params = new URL(request.url).searchParams
        const offset = offsetOf(params.get('after'))
        const limit = limitOf(params, 100, 500)
        if (offset === null || limit === null) return notFound()
        const rows = trashRows(db, user, state, accountsParam(params))
        const trashDays = Math.min(
          30,
          ...db.accounts.filter((a) => a.ownerId === user.id).map((a) => a.detail.policy.trashDays),
        )
        return HttpResponse.json({
          items: rows
            .slice(offset, offset + limit)
            .map(({ node, account }) => trashRowBody(db, state, node, account)),
          next: offset + limit < rows.length ? `o${offset + limit}` : null,
          total: rows.length,
          trashDays,
        })
      }),
    ),

    http.post(
      `${base}/files/trash/restore`,
      route(async ({ request }) => trashChange(request, 'restore')),
    ),
    http.post(
      `${base}/files/trash/purge`,
      route(async ({ request }) => trashChange(request, 'purge')),
    ),

    http.post(
      `${base}/files/trash/empty`,
      route(async ({ request }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const body = await kit.readJson<{ accounts: string[] }>(request)
        const named = Array.isArray(body.accounts) ? body.accounts.map(String) : null
        if (named) {
          for (const id of named) {
            const account = db.accounts.find((a) => a.id === id)
            if (!account || !seesFiles(db, user, account)) return notFound()
            if (!mayChange(user, account)) {
              return kit.problem(403, 'files.trash_forbidden', {
                message: filesErrorMessages['files.trash_forbidden'],
              })
            }
          }
        }
        const rows = trashRows(db, user, state, named).filter(({ account }) =>
          mayChange(user, account),
        )
        if (rows.some(({ account }) => account.detail.run)) {
          return kit.problem(409, 'sync.already_running', {
            message: accountMessages.alreadyRunning,
          })
        }
        for (const { node } of rows) purge(state, node)
        auditByAccount(db, user, rows, 'purge', 'empty')
        return HttpResponse.json({ purged: rows.length })
      }),
    ),

    http.get(
      `${base}/files/left-icloud`,
      route(({ request }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const params = new URL(request.url).searchParams
        const days = Number(params.get('days') ?? 30)
        if (!Number.isInteger(days) || days < 1 || days > 90) {
          return kit.problem(422, 'validation.failed')
        }
        const offset = offsetOf(params.get('after'))
        const limit = limitOf(params, 100, 500)
        if (offset === null || limit === null) return notFound()
        const rows = leftRows(db, user, state, accountsParam(params), days)
        const items: FileLeftRow[] = rows.slice(offset, offset + limit).map(({ node, account }) => {
          const t = totalsOf(state, node)
          return {
            ...itemBody(kit, state, node),
            path: crumbsOf(state, account, node.parentId),
            leftIcloudAt: new Date(node.leftAt ?? 0).toISOString(),
            nested: node.kind === 'folder' ? t.files + t.folders - 1 : 0,
          }
        })
        return HttpResponse.json({
          items,
          next: offset + limit < rows.length ? `o${offset + limit}` : null,
        })
      }),
    ),

    http.get(
      `${base}/files/search`,
      route(({ request }) => {
        const { db, user, state } = session()
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const params = new URL(request.url).searchParams
        const offset = offsetOf(params.get('after'))
        const limit = limitOf(params, 50, 200)
        if (offset === null || limit === null) return notFound()
        const found = searchFiles(db, user, params.get('q') ?? '', accountsParam(params))
        return HttpResponse.json({
          items: found.slice(offset, offset + limit).map(({ node, account }) => ({
            ...itemBody(kit, state, node),
            path: crumbsOf(state, account, node.parentId),
          })),
          total: found.length,
          next: offset + limit < found.length ? `o${offset + limit}` : null,
        })
      }),
    ),

    http.get(
      `${base}/accounts/:id/files`,
      route(({ params }) => {
        const found = settingsAccount(params)
        if ('error' in found) return found.error
        const { db, user, state, account } = found
        return HttpResponse.json(settingsBody(db, user, state, account))
      }),
    ),

    http.put(
      `${base}/accounts/:id/files`,
      route(async ({ params, request }) => {
        const found = settingsAccount(params)
        if ('error' in found) return found.error
        const { db, user, state, account, manage } = found
        if (!manage) return kit.problem(403, 'auth.forbidden')
        const body = await kit.readJson<FilesUpdate>(request)
        const drive = driveOf(state, account)
        // Choosing folders names them: for those who see the files only.
        // Left out, or sent as they are, the folders stay.
        const asked = body.selection?.folders
        const foldersChange =
          asked !== undefined &&
          JSON.stringify(Array.isArray(asked) ? asked.map(String) : null) !==
            JSON.stringify(drive.selection.folders)
        if (foldersChange && !seesFiles(db, user, account)) {
          return kit.problem(403, 'auth.forbidden')
        }
        const enabled = body.enabled === true
        if (folderBusy(account)) {
          return kit.problem(409, 'account.folder_moving', { message: folderMessages.moving })
        }
        const fields: Record<string, { code: string; message: string }> = {}
        // The account folder's `files/`, or the older layout's folder once set.
        const fixed = filesFolderFor(account, drive.folder)
        let folder = fixed
        if (body.folder !== undefined) {
          const asked = (typeof body.folder === 'string' ? body.folder : '')
            .trim()
            .replace(/\/+$/, '')
          if (fixed !== null && asked !== fixed) {
            fields.folder = {
              code: 'files.folder_fixed',
              message: filesErrorMessages['files.folder_fixed'],
            }
          } else if (fixed === null) {
            const problem = folderProblem(db, state, account, asked)
            if (problem) fields.folder = problem
            else folder = asked
          }
        } else if (folder === null && enabled) {
          // Left out: the default beside the photos folder.
          const fallback = defaultFilesFolder(account)
          const problem = folderProblem(db, state, account, fallback)
          if (problem) fields.folder = problem
          else folder = fallback
        }
        const selection = body.selection
          ? normalSelection(body.selection, drive.selection.folders, fields)
          : drive.selection
        if (Object.keys(fields).length > 0) return kit.validation(fields)
        const now = Date.now()
        const wasOn = drive.enabled
        const changes: string[] = []
        if (JSON.stringify(selection) !== JSON.stringify(drive.selection)) changes.push('selection')
        drive.selection = selection
        if (enabled && !wasOn) {
          if (drive.rootId === null) {
            // Turned on for the first time: the first listing waits to be downloaded.
            for (const node of firstListing(account.id, now)) state.nodes[node.id] = node
            drive.firstSyncAt = null
          }
          drive.folder = folder
          drive.enabled = true
          drive.enabledAt = now
          drive.rootId = rootIdOf(account.id)
          kit.audit(db, {
            actor: user,
            action: 'files.enable',
            message: filesAuditMessages.enabled,
            args: { actor: user.displayName },
            accountId: account.id,
            targetType: 'account',
            targetId: account.id,
          })
          if (body.startSync === true && !account.detail.run && account.status !== 'disabled') {
            startRun(db, account, user, now, 'manual', 40)
            drive.firstRunId = runIdOf(account)
            publish('sync.started', { accountId: account.id }, 'everyone')
          }
        } else if (!enabled && wasOn) {
          drive.enabled = false
          kit.audit(db, {
            actor: user,
            action: 'files.disable',
            message: filesAuditMessages.disabled,
            args: { actor: user.displayName },
            accountId: account.id,
            targetType: 'account',
            targetId: account.id,
          })
        } else if (changes.length > 0) {
          kit.audit(db, {
            actor: user,
            action: 'files.update',
            message: filesAuditMessages.updated,
            args: { actor: user.displayName },
            accountId: account.id,
            targetType: 'account',
            targetId: account.id,
            detail: { changed: changes },
          })
        }
        publish('account.updated', { accountId: account.id }, 'everyone')
        return HttpResponse.json(settingsBody(db, user, state, account))
      }),
    ),

    http.post(
      `${base}/accounts/:id/files/held/:decision`,
      route(({ params }) => {
        const found = settingsAccount(params)
        if ('error' in found) return found.error
        const { db, user, state, account, manage } = found
        if (!manage) return kit.problem(403, 'auth.forbidden')
        const decision = String(params.decision)
        if (decision !== 'confirm' && decision !== 'keep') return notFound()
        const drive = driveOf(state, account)
        if (!drive.held) {
          return kit.problem(409, 'account.nothing_held', { message: accountMessages.nothingHeld })
        }
        drive.held = null
        // As the server: the photos' wording, with `detail.what`.
        kit.audit(db, {
          actor: user,
          action: decision === 'confirm' ? 'deletions.confirm' : 'deletions.dismiss',
          message:
            decision === 'confirm' ? filesAuditMessages.heldConfirmed : filesAuditMessages.heldKept,
          args: { actor: user.displayName },
          accountId: account.id,
          targetType: 'account',
          targetId: account.id,
          detail: { what: 'files' },
        })
        publishChange(db, account, decision === 'confirm' ? 'removed' : 'synced')
        return HttpResponse.json(settingsBody(db, user, state, account))
      }),
    ),

    http.get(
      `${base}/accounts/:id/files/estimate`,
      route(({ params }) => {
        const found = settingsAccount(params)
        if ('error' in found) return found.error
        const { db, user, state, account, manage } = found
        if (!manage) return kit.problem(403, 'auth.forbidden')
        const drive = driveOf(state, account)
        if (drive.adp) {
          return kit.problem(409, 'files.unavailable', {
            message: filesErrorMessages['files.unavailable'],
          })
        }
        if (account.status === 'needs_reauth') {
          return kit.problem(409, 'account.needs_reauth', { message: accountMessages.needsReauth })
        }
        if (account.detail.run) {
          return kit.problem(409, 'sync.already_running', {
            message: accountMessages.alreadyRunning,
          })
        }
        if (state.estimate === 'busy') {
          return kit.problem(503, 'files.icloud_busy', {
            message: filesErrorMessages['files.icloud_busy'],
            args: { retryAfterSeconds: 120 },
          })
        }
        return HttpResponse.json(estimateBody(db, user, account, drive))
      }),
    ),
  ]

  async function trashChange(request: Request, change: 'restore' | 'purge') {
    const { db, user, state } = session()
    if (!user) return kit.problem(401, 'auth.unauthenticated')
    const ids = await readIds(request, 10_000)
    if (!ids) return kit.problem(422, 'validation.failed')
    const rows: { node: MockFileNode; account: MockAccount }[] = []
    for (const id of ids) {
      const node = nodeOf(state, id)
      const account = node ? db.accounts.find((a) => a.id === node.accountId) : undefined
      if (!node || !account || !seesFiles(db, user, account)) return notFound()
      if (node.trash) rows.push({ node, account })
    }
    if (rows.some(({ account }) => !mayChange(user, account))) {
      return kit.problem(403, 'files.trash_forbidden', {
        message: filesErrorMessages['files.trash_forbidden'],
      })
    }
    if (change === 'purge' && rows.some(({ account }) => account.detail.run)) {
      return kit.problem(409, 'sync.already_running', { message: accountMessages.alreadyRunning })
    }
    for (const { node, account } of rows) {
      if (change === 'purge') {
        purge(state, node)
        continue
      }
      // Its folders come back too when they are no longer there.
      const path = node.trash?.path ?? []
      let parentId: string | null = null
      for (const crumb of path) {
        state.nodes[crumb.id] ??= {
          id: crumb.id,
          accountId: account.id,
          parentId,
          kind: 'folder',
          name: crumb.name,
          size: null,
          modified: Date.now(),
          created: Date.now(),
          appFolder: false,
          state: 'ready',
          leftAt: null,
          trash: null,
          versions: [],
        }
        parentId = crumb.id
      }
      markTrash(state, node, undefined)
    }
    auditByAccount(db, user, rows, change, 'now')
    return HttpResponse.json(
      change === 'purge' ? { purged: rows.length } : { restored: rows.length },
    )
  }

  function auditByAccount(
    db: MockDb,
    user: MockUser,
    rows: { node: MockFileNode; account: MockAccount }[],
    change: 'restore' | 'purge',
    reason: 'now' | 'empty',
  ) {
    const byAccount = new Map<MockAccount, string[]>()
    for (const { node, account } of rows) {
      byAccount.set(account, [...(byAccount.get(account) ?? []), node.id])
    }
    for (const [account, list] of byAccount) {
      const one = list.length === 1
      kit.audit(db, {
        actor: user,
        action: change === 'restore' ? 'files.restore' : 'files.purge',
        message:
          change === 'restore'
            ? one
              ? filesAuditMessages.restoredOne
              : filesAuditMessages.restored
            : one
              ? filesAuditMessages.clearedOne
              : filesAuditMessages.cleared,
        args: { actor: user.displayName, count: list.length, account: account.name },
        accountId: account.id,
        targetType: 'account',
        targetId: account.id,
        detail: {
          count: list.length,
          ...(change === 'purge' ? { reason } : {}),
          items: list.slice(0, 100),
        },
      })
      publishChange(db, account, change === 'restore' ? 'restored' : 'purged')
    }
  }
}

/**
 * A selection as sent, checked: patterns at most 100 of up to 200
 * characters; a positive size. Folders left out stay as they were.
 */
function normalSelection(
  selection: Partial<FilesSelectionUpdate>,
  folders: string[] | null,
  fields: Record<string, { code: string; message: string }>,
): FilesSelection {
  const exclude = Array.isArray(selection.exclude) ? selection.exclude.map(String) : []
  if (exclude.length > 100 || exclude.some((p) => p.length > 200 || p.trim() === '')) {
    fields['selection.exclude'] = {
      code: 'value.invalid',
      message: linkMessages.valueInvalid,
    }
  }
  const max = selection.maxFileBytes ?? null
  if (max !== null && (!Number.isFinite(max) || max <= 0)) {
    fields['selection.maxFileBytes'] = {
      code: 'range.invalid',
      message: linkMessages.valueInvalid,
    }
  }
  return {
    folders:
      selection.folders === undefined
        ? folders
        : Array.isArray(selection.folders)
          ? selection.folders.map(String)
          : null,
    newFolders: selection.newFolders !== false,
    exclude: exclude.map((p) => p.trim()),
    maxFileBytes: max,
  }
}

function runIdOf(account: MockAccount): string | null {
  return account.detail.run?.id ?? null
}

function ming(db: MockDb): MockAccount | undefined {
  return db.accounts.find((a) => a.id === 'a_ming')
}

export const tweaks: Record<string, (db: MockDb) => void> = {
  /** No drive is backed up yet (the page that says how to turn it on). */
  'files-off': (db) => {
    const state = filesState(db)
    for (const drive of Object.values(state.drives)) {
      drive.enabled = false
      drive.folder = null
      drive.rootId = null
      drive.firstSyncAt = null
      drive.lastSyncAt = null
    }
    state.nodes = {}
  },
  /** Ming's drive in its first sync: listed, the files waiting to be downloaded. */
  'files-first-sync': (db) => {
    const state = filesState(db)
    const account = ming(db)
    const drive = state.drives.a_ming
    if (!account || !drive) return
    const now = Date.now()
    state.nodes = Object.fromEntries(
      Object.entries(state.nodes).filter(([, node]) => node.accountId !== 'a_ming'),
    )
    for (const node of firstListing('a_ming', now)) {
      // The top level's folders on the desktop and in documents are done.
      state.nodes[node.id] = node
    }
    drive.firstSyncAt = null
    drive.lastSyncAt = null
    drive.enabledAt = now
    startRun(db, account, null, now, 'schedule', 8_930)
    drive.firstRunId = account.detail.run?.id ?? null
    const run = account.detail.run
    if (run) {
      run.filesPerSecond = 0.05
      run.doneAtStart = 1_204
      run.startedAt = now - 600_000
      run.progressFrom = now - 596_000
    }
  },
  /** Ming's iCloud must sign in again: what was backed up stays browsable. */
  'files-reauth': (db) => {
    const account = ming(db)
    if (!account) return
    filesState(db)
    account.status = 'needs_reauth'
    account.statusSince = Date.now() - 6 * hour
  },
  /** Ming's iCloud has Advanced Data Protection on: the drive can't be read on the web. */
  'files-adp': (db) => {
    const drive = filesState(db).drives.a_ming
    if (drive) drive.adp = true
  },
  /** Meiling, a viewer of Ming's iCloud, sees its files too. */
  'files-viewer': (db) => {
    const drive = filesState(db).drives.a_ming
    if (drive && !drive.fileViewers.includes('u_meiling')) drive.fileViewers.push('u_meiling')
  },
  /** Dad's iCloud backs up its files too (two drives for the account filter). */
  'files-two-drives': (db) => {
    const state = filesState(db)
    const account = db.accounts.find((a) => a.id === 'a_meiling')
    const drive = account ? driveOf(state, account) : null
    if (!account || !drive) return
    const now = Date.now()
    for (const node of firstListing('a_meiling', now)) {
      state.nodes[node.id] = { ...node, state: node.kind === 'file' ? 'verified' : 'ready' }
    }
    drive.enabled = true
    drive.folder = defaultFilesFolder(account)
    drive.firstSyncAt = now - 10 * day
    drive.lastSyncAt = now - 2 * day
    drive.rootId = rootIdOf(account.id)
    account.status = 'ok'
  },
  /** Mirror mode held 128 of Ming's files that left iCloud at once. */
  'files-held': (db) => {
    const drive = filesState(db).drives.a_ming
    if (drive) drive.held = { count: 128, at: Date.now() - 2 * hour }
  },
  /** Ming chose two of the top-level folders of the drive. */
  'files-folders-chosen': (db) => {
    const drive = filesState(db).drives.a_ming
    if (drive) drive.selection = { ...drive.selection, folders: ['Documents', 'Scans'] }
  },
  /** iCloud throttles the estimate of the first turning on. */
  'files-estimate-busy': (db) => {
    filesState(db).estimate = 'busy'
  },
  /** The files' trash is empty. */
  'files-trash-empty': (db) => {
    const state = filesState(db)
    for (const node of Object.values(state.nodes)) {
      if (node.trash && state.nodes[node.id]) purge(state, node)
    }
  },
}
