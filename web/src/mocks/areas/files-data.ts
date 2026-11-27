/**
 * The mock's iCloud Drive backups: each account's drive as a tree of
 * folders and files, made relative to when the mock state was created. Big
 * folders keep their files virtual (`bulk`): the same parent and index
 * always give the same file, and only what changes about one of them
 * (removed, cleared) is stored.
 */
import type { DriveFileState, FilesSelection } from '@/api/types'

export const day = 86_400_000

export interface TrashMark {
  at: number
  /** Null: the account's mirror mode. */
  byId: string | null
  purgeAt: number
  /** Where it was when it was removed (the parent chain, top level first). */
  path: { id: string; name: string }[]
}

export interface MockFileNode {
  id: string
  accountId: string
  /** Null: the drive's top level. */
  parentId: string | null
  kind: 'folder' | 'file'
  name: string
  size: number | null
  modified: number
  created: number
  appFolder: boolean
  state: DriveFileState
  /** When it left iCloud; null while it is there. */
  leftAt: number | null
  /** Set on what was removed (a folder takes everything in it along). */
  trash: TrashMark | null
  /** Earlier contents kept after a change in iCloud. */
  versions: { id: string; size: number; modified: number; replaced: number }[]
  /** Folders whose files are made on the fly. */
  bulk?: Bulk
}

export interface Bulk {
  count: number
  /** Bytes of each file, about. */
  bytes: number
  stem: string
  extension: string
  /** The newest file's modified time; each next one a day older. */
  newest: number
}

export interface MockDrive {
  accountId: string
  enabled: boolean
  /** Advanced Data Protection: iCloud Drive can't be read on the web. */
  adp: boolean
  folder: string | null
  selection: FilesSelection
  /** Viewers who see the files too. */
  fileViewers: string[]
  firstSyncAt: number | null
  lastSyncAt: number | null
  /** The run that does the first sync, while it runs. */
  firstRunId: string | null
  rootId: string | null
}

export const everyFolder: FilesSelection = {
  folders: null,
  newFolders: true,
  exclude: [],
  maxFileBytes: null,
}

const KB = 1_000
const MB = 1_000_000
const GB = 1_000_000_000

/** Builds one drive's nodes in order, with ids that stay the same for the same account. */
class TreeBuilder {
  readonly nodes: MockFileNode[] = []
  private n = 0
  private readonly accountId: string
  private readonly now: number
  constructor(accountId: string, now: number) {
    this.accountId = accountId
    this.now = now
  }

  private next(): string {
    this.n += 1
    return `fi_${this.accountId.replace(/^a_/, '')}_${this.n}`
  }

  folder(
    parentId: string | null,
    name: string,
    daysAgo: number,
    extra: Partial<MockFileNode> = {},
  ): string {
    const id = this.next()
    const modified = this.now - daysAgo * day
    this.nodes.push({
      id,
      accountId: this.accountId,
      parentId,
      kind: 'folder',
      name,
      size: null,
      modified,
      created: modified - 40 * day,
      appFolder: false,
      state: 'ready',
      leftAt: null,
      trash: null,
      versions: [],
      ...extra,
    })
    return id
  }

  file(
    parentId: string | null,
    name: string,
    size: number,
    daysAgo: number,
    extra: Partial<MockFileNode> = {},
  ): string {
    const id = this.next()
    const modified = this.now - daysAgo * day
    this.nodes.push({
      id,
      accountId: this.accountId,
      parentId,
      kind: 'file',
      name,
      size,
      modified,
      created: modified - 2 * day,
      appFolder: false,
      state: 'verified',
      leftAt: null,
      trash: null,
      versions: [],
      ...extra,
    })
    return id
  }

  bulk(parentId: string | null, name: string, daysAgo: number, bulk: Omit<Bulk, 'newest'>) {
    return this.folder(parentId, name, daysAgo, {
      bulk: { ...bulk, newest: this.now - daysAgo * day },
    })
  }

  /**
   * A removed row: in the trash since `daysAgo` local days back (0 is earlier
   * today, whatever the time now), kept for `trashDays`.
   */
  trashed(daysAgo: number, byId: string | null, trashDays = 30): Partial<MockFileNode> {
    const midnight = new Date(this.now)
    midnight.setHours(0, 0, 0, 0)
    // Three hours ago, or midnight when that was yesterday; then the days back.
    const removed = new Date(Math.max(this.now - 3 * 3_600_000, midnight.getTime()))
    removed.setDate(removed.getDate() - daysAgo)
    const at = removed.getTime()
    return { trash: { at, byId, purgeAt: at + trashDays * day, path: [] } }
  }

  left(daysAgo: number): Partial<MockFileNode> {
    return { leftAt: this.now - daysAgo * day - 5 * 3_600_000 }
  }
}

/** Ming's drive: the folders of the designs, a large scans folder, a few things that left iCloud and a trash. */
function mingDrive(b: TreeBuilder, now: number): void {
  const desktop = b.folder(null, 'Desktop', 7)
  const documents = b.folder(null, 'Documents', 9)
  b.bulk(null, 'Pages', 28, { count: 38, bytes: 16 * MB, stem: 'Document', extension: 'pages' })
  b.folder(null, 'Numbers', 60, { appFolder: true })
  const scans = b.folder(null, 'Scans', 2)
  const downloads = b.bulk(null, 'Downloads', 4, {
    count: 311,
    bytes: 58 * MB,
    stem: 'Download',
    extension: 'pdf',
  })
  b.bulk(null, 'Shortcuts', 90, {
    count: 9,
    bytes: 110 * KB,
    stem: 'Shortcut',
    extension: 'shortcut',
  })
  b.file(null, 'Home network settings.txt', 2 * KB, 86)
  // Pages is an app's own folder.
  const pages = b.nodes.find((n) => n.name === 'Pages')
  if (pages) pages.appFolder = true

  // Desktop
  b.bulk(desktop, 'Screenshots', 7, {
    count: 205,
    bytes: 1.4 * MB,
    stem: 'Screenshot',
    extension: 'png',
  })
  const temp = b.folder(desktop, 'Temp', 15)
  b.file(temp, 'IMG_2231 copy.jpg', 2.1 * MB, 16, b.left(15))
  b.file(temp, 'Boarding pass.pdf', 180 * KB, 15)
  b.file(desktop, 'Screen recording 2026-10-02.mov', 318 * MB, 56, b.left(9))
  b.file(desktop, 'Untitled presentation.key', 86 * MB, 30, b.trashed(27, 'u_ming'))
  b.file(desktop, 'Grocery list.txt', 1 * KB, 3)
  b.file(desktop, 'Screenshot 2026-11-20 at 09.12.png', 1.2 * MB, 7)

  // Documents
  const taxes = b.folder(documents, 'Taxes', 1)
  b.bulk(taxes, '2024 return', 1, { count: 12, bytes: 640 * KB, stem: 'Receipt', extension: 'pdf' })
  b.bulk(taxes, 'Withholding slips', 105, {
    count: 6,
    bytes: 95 * KB,
    stem: 'Slip',
    extension: 'pdf',
  })
  b.file(taxes, '2024 income tax return.pdf', 1.2 * MB, 1, {
    versions: [{ id: 'v1', size: 1.1 * MB, modified: now - 3 * day, replaced: now - 1 * day }],
  })
  b.file(taxes, 'Medical receipts.numbers', 384 * KB, 8)
  b.file(taxes, 'Mortgage interest statement.pdf', 212 * KB, 86, b.left(40))
  b.file(taxes, 'Insurance premium receipt.jpg', 2.8 * MB, 91)
  b.file(taxes, 'Donation receipt.heic', 1.9 * MB, 134)
  b.file(taxes, 'Tax filing walkthrough.mov', 486 * MB, 181)
  b.file(taxes, 'Household budget.key', 48.2 * MB, 193)
  b.file(taxes, 'Notes.txt', 4 * KB, 199)
  b.file(taxes, 'Old returns.zip', 28 * MB, 544)
  b.file(taxes, '2019 tax draft.numbers', 212 * KB, 400, b.trashed(0, 'u_ming'))
  const insurance = b.folder(documents, 'Insurance', 12)
  const car = b.folder(insurance, 'Old car insurance', 300, b.left(6))
  b.bulk(car, 'Claims', 300, { count: 4, bytes: 350 * KB, stem: 'Claim', extension: 'pdf' })
  b.file(car, 'Policy 2021.pdf', 520 * KB, 300)
  const work = b.folder(documents, 'Work', 5)
  b.file(work, 'Meeting notes draft.txt', 6 * KB, 30, b.left(24))
  b.file(work, 'Quarterly plan.pages', 2.4 * MB, 5)
  b.file(work, 'Team photo.png', 3.6 * MB, 20)
  b.file(work, 'Server log.log', 3.4 * MB, 2)
  b.file(work, 'Interview recording.m4a', 24 * MB, 40)
  b.folder(documents, 'New folder', 2)
  const travel = b.folder(documents, 'Travel', 30)
  b.file(travel, 'Tokyo itinerary.pdf', 640 * KB, 400)
  b.file(travel, 'Tokyo hotel booking.pdf', 210 * KB, 410)
  b.file(travel, 'Tokyo subway map.jpg', 3.1 * MB, 395)
  const laptop = b.folder(documents, 'Old laptop backup', 700, b.trashed(20, 'u_ming'))
  b.bulk(laptop, 'Home', 700, { count: 1_203, bytes: 10.4 * MB, stem: 'File', extension: 'dat' })

  // Scans: large enough that a ZIP of it asks first.
  b.bulk(scans, '2026', 2, { count: 1_912, bytes: 5.6 * MB, stem: 'Scan 2026', extension: 'pdf' })
  b.bulk(scans, '2025', 330, { count: 2_340, bytes: 5.2 * MB, stem: 'Scan 2025', extension: 'pdf' })
  b.bulk(scans, '2024', 700, { count: 1_786, bytes: 5.1 * MB, stem: 'Scan 2024', extension: 'pdf' })
  b.bulk(scans, 'Earlier', 1_100, { count: 1_604, bytes: 5.3 * MB, stem: 'Scan', extension: 'pdf' })
  b.bulk(scans, 'Warranties and manuals', 60, {
    count: 18,
    bytes: 1.8 * MB,
    stem: 'Manual',
    extension: 'pdf',
  })
  b.file(scans, 'Household register.pdf', 3.4 * MB, 140)
  b.file(scans, 'Property deed.pdf', 8.1 * MB, 163)
  b.file(scans, "Hua's drawing.jpg", 4.6 * MB, 237)
  b.file(scans, 'Old album scans.zip', 2.3 * GB, 655)

  b.file(downloads, 'Installer backup.zip', 1.4 * GB, 70, b.left(29))
}

/** Hua's drive: a few school things. */
function huaDrive(b: TreeBuilder): void {
  const documents = b.folder(null, 'Documents', 3)
  const school = b.folder(documents, 'School', 3)
  b.file(school, 'Science report.pdf', 2.2 * MB, 3)
  b.file(school, 'Reading list.txt', 3 * KB, 12)
  b.file(school, 'Class trip.mov', 120 * MB, 30)
  const desktop = b.folder(null, 'Desktop', 6)
  b.file(desktop, 'Drawing.png', 2.6 * MB, 6)
  const pages = b.folder(null, 'Pages', 18, { appFolder: true })
  b.file(pages, 'Essay.pages', 1.1 * MB, 18)
}

/** The drives as the mock starts: Ming's and Hua's are backed up, the others are not turned on. */
export function seedDrives(
  accounts: readonly { id: string; backupPath: string }[],
  now: number,
): { drives: Record<string, MockDrive>; nodes: MockFileNode[] } {
  const drives: Record<string, MockDrive> = {}
  const nodes: MockFileNode[] = []
  for (const account of accounts) {
    const b = new TreeBuilder(account.id, now)
    const on = account.id === 'a_ming' || account.id === 'a_hua'
    if (account.id === 'a_ming') mingDrive(b, now)
    else if (account.id === 'a_hua') huaDrive(b)
    for (const node of b.nodes) {
      if (node.trash) node.trash.path = pathOf(b.nodes, node.parentId)
    }
    nodes.push(...b.nodes)
    drives[account.id] = {
      accountId: account.id,
      enabled: on,
      adp: false,
      folder: on ? `${account.backupPath}-files` : null,
      selection: everyFolder,
      fileViewers: [],
      firstSyncAt: on ? now - 40 * day : null,
      lastSyncAt: on ? now - 6 * 3_600_000 : null,
      firstRunId: null,
      rootId: on ? rootIdOf(account.id) : null,
    }
  }
  return { drives, nodes }
}

/** The top level's id of an account's drive. */
export function rootIdOf(accountId: string): string {
  return `fr_${accountId.replace(/^a_/, '')}`
}

/** The parent chain of a folder, top level first (without the top level). */
function pathOf(nodes: readonly MockFileNode[], parentId: string | null) {
  const out: { id: string; name: string }[] = []
  let id = parentId
  while (id) {
    const node = nodes.find((n) => n.id === id)
    if (!node) break
    out.unshift({ id: node.id, name: node.name })
    id = node.parentId
  }
  return out
}

/** A drive's top level freshly listed by the first sync: every file waits to be downloaded. */
export function firstListing(accountId: string, now: number): MockFileNode[] {
  const b = new TreeBuilder(accountId, now)
  if (accountId === 'a_hua') huaDrive(b)
  else mingDrive(b, now)
  return b.nodes
    .filter((n) => !n.trash)
    .map((n) => ({
      ...n,
      leftAt: null,
      versions: [],
      state: n.kind === 'file' ? 'pending' : 'ready',
    }))
}
