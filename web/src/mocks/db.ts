/**
 * The mock API's state: users, accounts, notifications and the session, for
 * development and tests while there is no server. Names, addresses and numbers
 * are made up. In the browser the state is kept in sessionStorage so it
 * survives reloads; `?mock=<scenario>` resets it.
 */
import type {
  AccountStatus,
  AvatarColor,
  ChannelKind,
  Language,
  NotificationLink,
  Role,
  Severity,
  ThemePreference,
} from '@/api/types'

import { seedAccountDetail, type MockAccountDetail } from './accounts-seed'

export const mockPassword = 'correct horse battery staple'
export const mockSetupCode = 'K7QP-4XWM-9TDA'
/** The one code the mock authenticator accepts. */
export const mockTotpCode = '246810'
export const mockRecoveryCodes = [
  'H4KD-92MF',
  'PW7Q-3XNA',
  'ZT6R-8CJE',
  'M2VB-5YLU',
  'QA9N-7GKS',
  'D3XF-6WRT',
  'L8CE-2HPV',
  'B5UJ-4QMZ',
]
export const maxFailedSignIns = 5
export const lockMinutes = 15

export interface MockUser {
  id: string
  username: string
  displayName: string
  role: Role
  avatarColor: AvatarColor
  password: string
  totpEnabled: boolean
  /** A secret handed out by /me/totp/setup and not yet confirmed. */
  totpPending: string | null
  recoveryCodes: string[]
  language: Language | null
  theme: ThemePreference
  notifications: { accountProblems: boolean; syncReports: boolean; system: boolean }
  failedSignIns: number
  lockedUntil: number | null
  mustChangePassword: boolean
  /** Disabled by an administrator: cannot sign in (users area). */
  disabled?: boolean
  /** When the user last signed in (users area). */
  lastLoginAt?: number | null
  /** When the user last used the website as themself (users area). */
  lastActiveAt?: number | null
  channels: {
    id: string
    kind: ChannelKind
    name: string
    /** The user's own address; null: the shared one. */
    address: string | null
    /** The shared address (ntfy's topic, Telegram's chat), if any. */
    defaultAddress: string | null
    takesAddress: boolean
    enabled: boolean
  }[]
}

export interface MockAccount {
  id: string
  name: string
  appleId: string
  ownerId: string
  viewerIds: string[]
  status: AccountStatus
  statusSince: number | null
  itemCount: number
  lastSuccessAt: number | null
  nextRunAt: number | null
  detail: MockAccountDetail
}

/** A folder backups may go under (the engine's allowed roots), with its disk. */
export interface MockRoot {
  path: string
  totalBytes: number
  freeBytes: number
}

export interface MockNotification {
  id: string
  userId: string
  kind: string
  severity: Severity
  needsAction: boolean
  createdAt: number
  readAt: number | null
  accountId: string | null
  params: Record<string, string | number>
  link: NotificationLink | null
}

export interface MockAuditEntry {
  id: string
  at: number
  actorUserId: string | null
  actorName: string | null
  /** While the super administrator (the actor) was signed in as someone: the person. */
  actingAsUserId?: string | null
  actingAsName?: string | null
  action: string
  message: string
  args: Record<string, unknown>
  accountId: string | null
  targetType: string | null
  targetId: string | null
  detail: Record<string, unknown>
}

export interface MockSession {
  state: 'anonymous' | 'totp_required' | 'authenticated'
  userId: string | null
  csrfToken: string
  /** First-run setup: the setup code was accepted in this session. */
  setupCodeAccepted: boolean
  setupFailures: number
  /** When this session signed in (a recent sign-in proves the password, as the server counts it). */
  signedInAt: number
  /** Until when the password was confirmed again (`POST /session/elevate`). */
  elevatedUntil: number
  /**
   * While the super administrator is signed in as someone else: the super
   * administrator (`userId` is then the person).
   */
  impersonatorId?: string | null
  /** Since when (ms). */
  actingSince?: number
  /** The session's own user last proved it was them (ms), and how: for the 15-minute window. */
  confirmedAt?: number
  confirmedWith?: 'password' | 'passkey' | null
  /** The last request that counts as activity (not the website's polls), for the 60-minute idle end. */
  lastActiveAt?: number
  /** Why the session's user last changed, for `409 auth.user_changed`. */
  changeReason?: string | null
}

export interface MockDb {
  scenario: Scenario
  users: MockUser[]
  accounts: MockAccount[]
  notifications: MockNotification[]
  vault: Record<string, { freedBytes: number; onlyInVaultCount: number; trashCount: number }>
  roots: MockRoot[]
  /** The cache folder (thumbnails and previews) and its size. */
  cache: { path: string; usedBytes: number }
  update: { version: string } | null
  systemWarnings: number
  /** Instance settings the mock needs across areas. */
  settings: { requireTotp: boolean; usersMayLinkAccounts: boolean }
  /**
   * Until when the server is unreachable (an upgrade restarting it, or an
   * outage a tweak starts, until `server-back`); 0 when up.
   */
  serverDownUntil: number
  /** The audit log, newest last. */
  audit: MockAuditEntry[]
  /** Each area's own state (see kit.ts `areaState`). */
  areas: Record<string, unknown>
  session: MockSession
  nextId: number
}

export const scenarios = ['signed-out', 'first-run', 'user', 'admin', 'super-admin'] as const
export type Scenario = (typeof scenarios)[number]

export function isScenario(value: unknown): value is Scenario {
  return typeof value === 'string' && (scenarios as readonly string[]).includes(value)
}

const hour = 3_600_000
const day = 24 * hour

function token(): string {
  const bytes = new Uint8Array(16)
  crypto.getRandomValues(bytes)
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('')
}

/** A clock time today (or `daysAgo` days back), local time. */
function at(daysAgo: number, hours: number, minutes: number, now: Date): number {
  const date = new Date(now.getFullYear(), now.getMonth(), now.getDate() - daysAgo, hours, minutes)
  return date.getTime()
}

function user(
  partial: Pick<MockUser, 'id' | 'username' | 'displayName' | 'role' | 'avatarColor'> &
    Partial<MockUser>,
): MockUser {
  return {
    password: mockPassword,
    totpEnabled: false,
    totpPending: null,
    recoveryCodes: [],
    language: null,
    theme: 'system',
    notifications: { accountProblems: true, syncReports: false, system: true },
    failedSignIns: 0,
    lockedUntil: null,
    mustChangePassword: false,
    // The server has ntfy channels only.
    // Shared channels are off until the person turns them on (2026-11-27).
    channels: [
      {
        id: 'ch_ntfy',
        kind: 'ntfy',
        name: 'ntfy',
        address: null,
        defaultAddress: 'wang-family-vault',
        takesAddress: true,
        enabled: false,
      },
    ],
    ...partial,
  }
}

function household(now: Date): Pick<MockDb, 'users' | 'accounts' | 'notifications' | 'vault'> {
  const users: MockUser[] = [
    user({
      id: 'u_ming',
      username: 'ming',
      displayName: 'Ming Wang',
      role: 'super_admin',
      avatarColor: 0,
    }),
    user({
      id: 'u_meiling',
      username: 'meiling',
      displayName: 'Meiling Chen',
      role: 'admin',
      avatarColor: 1,
      totpEnabled: true,
      recoveryCodes: mockRecoveryCodes.slice(),
    }),
    user({ id: 'u_hua', username: 'hua', displayName: 'Hua Wang', role: 'user', avatarColor: 2 }),
    // An administrator created this account with a temporary password.
    user({
      id: 'u_qiang',
      username: 'qiang',
      displayName: 'Qiang Wang',
      role: 'user',
      avatarColor: 3,
      mustChangePassword: true,
    }),
  ]
  const accountRows: Omit<MockAccount, 'detail'>[] = [
    {
      id: 'a_ming',
      name: "Ming's iCloud",
      appleId: 'ming.wang@example.com',
      ownerId: 'u_ming',
      viewerIds: ['u_meiling'],
      status: 'ok',
      statusSince: at(0, 3, 12, now),
      itemCount: 18_432,
      lastSuccessAt: at(0, 3, 12, now),
      nextRunAt: at(-1, 3, 0, now),
    },
    {
      id: 'a_hua',
      name: "Hua's iCloud",
      appleId: 'hua.wang@example.com',
      ownerId: 'u_hua',
      // Meiling gave Ming access today.
      viewerIds: ['u_ming'],
      status: 'syncing',
      statusSince: at(0, 2, 40, now),
      itemCount: 3_208,
      lastSuccessAt: null,
      nextRunAt: null,
    },
    {
      id: 'a_meiling',
      name: "Meiling's iCloud",
      appleId: 'meiling.chen@example.com',
      ownerId: 'u_meiling',
      viewerIds: ['u_ming'],
      status: 'needs_reauth',
      statusSince: at(2, 3, 0, now),
      itemCount: 26_915,
      lastSuccessAt: at(2, 3, 0, now),
      nextRunAt: null,
    },
    {
      id: 'a_dad',
      name: "Dad's iCloud",
      appleId: 'qiang.wang@example.com',
      ownerId: 'u_qiang',
      viewerIds: [],
      status: 'error',
      statusSince: at(1, 3, 20, now),
      itemCount: 9_870,
      lastSuccessAt: at(5, 3, 10, now),
      nextRunAt: null,
    },
    {
      id: 'a_ming_old',
      name: "Ming's old iCloud",
      appleId: 'ming.old@example.com',
      ownerId: 'u_ming',
      viewerIds: [],
      status: 'disabled',
      statusSince: new Date(2025, 2, 2).getTime(),
      itemCount: 2_104,
      lastSuccessAt: new Date(2025, 2, 2, 3, 0).getTime(),
      nextRunAt: null,
    },
  ]
  const accounts: MockAccount[] = accountRows.map((row) => ({
    ...row,
    detail: seedAccountDetail(row.id, now),
  }))
  let n = 0
  const notifications: MockNotification[] = []
  const add = (userId: string, item: Omit<MockNotification, 'id' | 'userId'>) => {
    n += 1
    notifications.push({ id: `n_${n}`, userId, ...item })
  }
  for (const admin of ['u_ming', 'u_meiling']) {
    add(admin, {
      kind: 'account.needs_reauth',
      severity: 'warning',
      needsAction: true,
      createdAt: at(2, 3, 0, now),
      readAt: null,
      accountId: 'a_meiling',
      params: { owner: 'Meiling Chen' },
      link: { kind: 'account', accountId: 'a_meiling' },
    })
    add(admin, {
      kind: 'sync.failed',
      severity: 'error',
      needsAction: true,
      createdAt: at(1, 3, 20, now),
      readAt: null,
      accountId: 'a_dad',
      params: { reason: 'disk_full', freeBytes: 2_100_000_000, failures: 5 },
      link: { kind: 'account', accountId: 'a_dad' },
    })
    add(admin, {
      kind: 'tls.expiring',
      severity: 'warning',
      needsAction: true,
      createdAt: at(0, 9, 0, now),
      readAt: null,
      accountId: null,
      params: {
        domain: 'photos.example.com',
        days: 12,
        expiresAt: new Date(now.getTime() + 12 * day).toISOString(),
      },
      link: { kind: 'system', section: 'network' },
    })
    add(admin, {
      kind: 'sync.completed',
      severity: 'success',
      needsAction: false,
      createdAt: at(0, 3, 12, now),
      readAt: at(0, 8, 0, now),
      accountId: 'a_ming',
      params: { added: 24, updated: 3 },
      link: null,
    })
    add(admin, {
      kind: 'sync.started',
      severity: 'info',
      needsAction: false,
      createdAt: at(0, 2, 40, now),
      readAt: at(0, 8, 0, now),
      accountId: 'a_hua',
      params: { owner: 'Hua Wang', first: 1 },
      link: null,
    })
  }
  add('u_hua', {
    kind: 'sync.started',
    severity: 'info',
    needsAction: false,
    createdAt: at(0, 2, 40, now),
    readAt: null,
    accountId: 'a_hua',
    params: { owner: 'Hua Wang', first: 1 },
    link: null,
  })
  add('u_qiang', {
    kind: 'sync.failed',
    severity: 'error',
    needsAction: true,
    createdAt: at(1, 3, 20, now),
    readAt: null,
    accountId: 'a_dad',
    params: { reason: 'disk_full', freeBytes: 2_100_000_000, failures: 5 },
    link: { kind: 'account', accountId: 'a_dad' },
  })
  return {
    users,
    accounts,
    notifications,
    vault: {
      u_ming: { freedBytes: 128_000_000_000, onlyInVaultCount: 9_412, trashCount: 0 },
      u_meiling: { freedBytes: 46_000_000_000, onlyInVaultCount: 3_890, trashCount: 9 },
      u_hua: { freedBytes: 0, onlyInVaultCount: 0, trashCount: 0 },
      u_qiang: { freedBytes: 0, onlyInVaultCount: 0, trashCount: 0 },
    },
  }
}

const signedInAs: Partial<Record<Scenario, string>> = {
  user: 'u_hua',
  admin: 'u_meiling',
  'super-admin': 'u_ming',
}

export function createDb(scenario: Scenario, now = new Date()): MockDb {
  const base =
    scenario === 'first-run'
      ? { users: [], accounts: [], notifications: [], vault: {} }
      : household(now)
  const roots: MockRoot[] =
    scenario === 'first-run'
      ? [{ path: '/icloud', totalBytes: 3_600_000_000_000, freeBytes: 3_600_000_000_000 }]
      : [
          { path: '/icloud', totalBytes: 3_600_000_000_000, freeBytes: 2_540_000_000_000 },
          { path: '/icloud-2', totalBytes: 122_100_000_000, freeBytes: 2_100_000_000 },
        ]
  const userId = signedInAs[scenario] ?? null
  return {
    scenario,
    ...base,
    update: scenario === 'first-run' ? null : { version: '1.4.0' },
    systemWarnings: scenario === 'first-run' ? 0 : 1,
    settings: { requireTotp: false, usersMayLinkAccounts: true },
    roots,
    cache: { path: '/cache', usedBytes: scenario === 'first-run' ? 0 : 42_000_000_000 },
    serverDownUntil: 0,
    audit: [],
    areas: {},
    session: {
      state: userId ? 'authenticated' : 'anonymous',
      userId,
      csrfToken: token(),
      setupCodeAccepted: false,
      setupFailures: 0,
      // The scenarios start signed in for a while: not recent enough to skip the password.
      signedInAt: userId ? Date.now() - 60 * 60_000 : 0,
      elevatedUntil: 0,
    },
    nextId: 100,
  }
}

export function newToken(): string {
  return token()
}

const storageKey = 'icloud-vault.mock-db'

/** The state for this tab: from sessionStorage when there is one. */
export function loadDb(fallback: Scenario): MockDb {
  try {
    const raw = window.sessionStorage.getItem(storageKey)
    if (raw) {
      const parsed = JSON.parse(raw) as MockDb
      if (isScenario(parsed.scenario)) return parsed
    }
  } catch {
    // Fall back to a fresh state.
  }
  return createDb(fallback)
}

export function saveDb(db: MockDb): void {
  try {
    window.sessionStorage.setItem(storageKey, JSON.stringify(db))
  } catch {
    // The state then lasts for this page only.
  }
}
