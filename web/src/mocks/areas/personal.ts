/**
 * Mock handlers: the signed-in user's own browsers (`/me/sessions`), as the
 * server answers them (crates/icv-server src/routes/me.rs): the list without
 * sign-ins still waiting for their second step or already expired, signing
 * out one browser or every other one, audited with the server's messages.
 *
 * Every session lives here, this tab's too: it is the sign-in in
 * `db.session`, so signing out or in again in this tab ends it or starts a
 * new one. The users area counts each user's browsers (`usersState().sessions`);
 * the two stay in step: a change in that count (an administrator signed a
 * user out, disabled them or set their password) signs out browsers here,
 * and every change here writes the count back. A new password signs out the
 * user's other browsers, as on the server.
 *
 * The notification choices are saved by the core (`PATCH /me/preferences`
 * in ../handlers.ts); a tweak here can make that fail.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import { mockPassword, type MockDb, type MockUser } from '../db'
import { areaState, type MockKit } from '../kit'

import { usersState } from './users'

import type { Count, SessionInfo, SessionList } from '@/api/types'

const minute = 60_000
const hour = 60 * minute
const day = 24 * hour

/** The server's session lifetimes: 7 days without use, 30 days after signing in at most. */
export const sessionIdle = 7 * day
export const sessionAbsolute = 30 * day

/** The address this tab signs in from, on the home network. */
export const thisAddress = '192.168.1.20'

export interface MockBrowserSession {
  /** A number written as a string, like the server's ids. */
  id: string
  userId: string
  createdAt: number
  lastSeenAt: number
  ip: string | null
  userAgent: string | null
}

export interface PersonalState {
  /** Every user's signed-in browsers, this tab's included. */
  sessions: MockBrowserSession[]
  /** This tab's session: which sign-in (`db.session`) it belongs to. */
  current: { id: string; userId: string; signedInAt: number } | null
  /** Each user's password when last looked at: a new one signs out their other browsers. */
  passwords: Record<string, string>
  /** Each user's count in the users area when last written or read. */
  counted: Record<string, number>
  /**
   * Requests that fail before any answer (the server out of reach), for the
   * error states: the next load of the list takes the whole service away
   * (`sessions-unreachable`); the next notification choices saved and the
   * next sign-outs fail on their own.
   */
  unreachable: { list: boolean; preferences: number; revoke: number }
  nextId: number
}

const agents = {
  chromeMac:
    'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36',
  safariMac:
    'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15',
  safariIphone:
    'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1',
  edgeWindows:
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0',
  firefoxWindows:
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:132.0) Gecko/20100101 Firefox/132.0',
  samsungAndroid:
    'Mozilla/5.0 (Linux; Android 14; SAMSUNG SM-S921B) AppleWebKit/537.36 (KHTML, like Gecko) SamsungBrowser/26.0 Chrome/122.0.0.0 Mobile Safari/537.36',
  chromeAndroid:
    'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36',
  chromeIpad:
    'Mozilla/5.0 (iPad; CPU OS 17_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/131.0.6778.73 Mobile/15E148 Safari/604.1',
}

type Seed = Omit<MockBrowserSession, 'id' | 'userId'>

/** A clock time `daysAgo` days back, never later than five minutes ago. */
function past(now: number, daysAgo: number, hours: number, minutes: number): number {
  const today = new Date(now)
  const at = new Date(
    today.getFullYear(),
    today.getMonth(),
    today.getDate() - daysAgo,
    hours,
    minutes,
  ).getTime()
  return Math.min(at, now - 5 * minute)
}

/**
 * Each user's browsers, the one they would use in this tab first; as many
 * are used as the users area counts.
 */
function pools(now: number): Record<string, Seed[]> {
  return {
    u_ming: [
      {
        createdAt: past(now, 12, 8, 40),
        lastSeenAt: past(now, 0, 7, 55),
        ip: '192.168.1.12',
        userAgent: agents.safariMac,
      },
      {
        createdAt: past(now, 20, 22, 5),
        lastSeenAt: now - 35 * minute,
        ip: '192.168.1.31',
        userAgent: agents.safariIphone,
      },
      {
        createdAt: past(now, 4, 10, 12),
        lastSeenAt: past(now, 2, 16, 40),
        ip: '198.51.100.23',
        userAgent: agents.firefoxWindows,
      },
    ],
    u_meiling: [
      {
        createdAt: now - hour,
        lastSeenAt: now - 2 * minute,
        ip: '192.168.1.21',
        userAgent: agents.chromeMac,
      },
      {
        createdAt: past(now, 9, 21, 40),
        lastSeenAt: now - 25 * minute,
        ip: '192.168.1.37',
        userAgent: agents.safariIphone,
      },
      {
        createdAt: past(now, 3, 9, 5),
        lastSeenAt: past(now, 1, 17, 48),
        ip: '203.0.113.58',
        userAgent: agents.edgeWindows,
      },
      {
        createdAt: past(now, 26, 20, 15),
        lastSeenAt: past(now, 6, 22, 10),
        ip: '100.64.12.7',
        userAgent: agents.samsungAndroid,
      },
    ],
    u_hua: [
      {
        createdAt: past(now, 1, 19, 20),
        lastSeenAt: now - 3 * hour,
        ip: '192.168.1.44',
        userAgent: agents.chromeAndroid,
      },
      {
        createdAt: past(now, 5, 20, 30),
        lastSeenAt: past(now, 2, 21, 5),
        ip: '192.168.1.45',
        userAgent: agents.chromeIpad,
      },
    ],
  }
}

/** A browser for users the pools do not cover. */
function filler(now: number, index: number): Seed {
  return {
    createdAt: past(now, 2 + index, 20, 0),
    lastSeenAt: past(now, 1 + index, 21, 30),
    ip: `192.168.1.${60 + index}`,
    userAgent: agents.safariMac,
  }
}

/** This browser's user agent, as the server reads it from the request. */
function thisBrowser(request?: Request): string | null {
  const header = request?.headers.get('User-Agent')
  if (header) return header.slice(0, 256)
  return typeof navigator === 'undefined' ? null : navigator.userAgent.slice(0, 256)
}

function signedInHere(db: MockDb): string | null {
  return db.session.state === 'authenticated' ? db.session.userId : null
}

/** Who each scenario starts signed in as (db.ts). */
const scenarioUser: Partial<Record<MockDb['scenario'], string>> = {
  user: 'u_hua',
  admin: 'u_meiling',
  'super-admin': 'u_ming',
}

/**
 * The state is made the first time it is needed, which may be after this
 * tab signed out and in again or a password changed: only the scenario's own
 * sign-in is one of the counted browsers, and a user whose password is no
 * longer the one they started with kept no other browser (the server signs
 * them out).
 */
function seed(db: MockDb): PersonalState {
  const now = Date.now()
  const counts = usersState(db).sessions
  const signedIn = signedInHere(db)
  const here = signedIn && scenarioUser[db.scenario] === signedIn ? signedIn : null
  const seeds: (Seed & { userId: string; here: boolean })[] = []
  for (const user of db.users) {
    const kept = user.password === mockPassword ? Infinity : user.id === here ? 1 : 0
    const count = Math.min(counts[user.id] ?? 0, kept)
    const pool = pools(now)[user.id] ?? []
    for (let index = 0; index < count; index += 1) {
      const isHere = index === 0 && user.id === here
      const base = pool[index] ?? filler(now, index)
      seeds.push(
        isHere
          ? {
              userId: user.id,
              here: true,
              createdAt: db.session.signedInAt || now,
              lastSeenAt: now,
              ip: thisAddress,
              userAgent: thisBrowser(),
            }
          : { ...base, userId: user.id, here: false },
      )
    }
  }
  // The server numbers sessions as they are made.
  seeds.sort((a, b) => a.createdAt - b.createdAt)
  let nextId = 41
  let current: PersonalState['current'] = null
  const sessions = seeds.map(({ here: isHere, ...rest }) => {
    const session = { ...rest, id: String(nextId++) }
    if (isHere) current = { id: session.id, userId: rest.userId, signedInAt: db.session.signedInAt }
    return session
  })
  return {
    sessions,
    current,
    passwords: Object.fromEntries(db.users.map((u) => [u.id, u.password])),
    counted: Object.fromEntries(db.users.map((u) => [u.id, counts[u.id] ?? 0])),
    unreachable: { list: false, preferences: 0, revoke: 0 },
    nextId,
  }
}

export function personalState(db: MockDb): PersonalState {
  return areaState(db, 'personal', () => seed(db))
}

function expiresAt(session: MockBrowserSession): number {
  return Math.min(session.lastSeenAt + sessionIdle, session.createdAt + sessionAbsolute)
}

/** Writes each user's count back to the users area. */
function writeCounts(db: MockDb, state: PersonalState): void {
  const counts = usersState(db).sessions
  for (const user of db.users) {
    const n = state.sessions.filter((s) => s.userId === user.id).length
    counts[user.id] = n
    state.counted[user.id] = n
  }
}

/**
 * Brings the sessions up to date with the rest of the mock: this tab's
 * sign-in, expiry, new passwords, disabled and deleted users, and what the
 * users area did to its counts.
 */
export function settleSessions(db: MockDb, request?: Request): PersonalState {
  const state = personalState(db)
  const now = Date.now()
  const here = signedInHere(db)
  const current = state.current
  if (current && (current.userId !== here || current.signedInAt !== db.session.signedInAt)) {
    // This tab signed out (or in as someone else): that session ended.
    state.sessions = state.sessions.filter((s) => s.id !== current.id)
    state.current = null
  }
  if (here && !state.current) {
    const id = String(state.nextId++)
    state.sessions.push({
      id,
      userId: here,
      createdAt: db.session.signedInAt || now,
      lastSeenAt: now,
      ip: thisAddress,
      userAgent: thisBrowser(request),
    })
    state.current = { id, userId: here, signedInAt: db.session.signedInAt }
  }
  const currentId = state.current?.id
  const counts = usersState(db).sessions
  const users = new Map(db.users.map((u) => [u.id, u]))
  state.sessions = state.sessions.filter((s) => {
    const user = users.get(s.userId)
    if (!user || user.disabled) return false
    if (s.id === currentId) return true
    return expiresAt(s) > now
  })
  for (const user of db.users) {
    const known = state.passwords[user.id]
    if (known !== undefined && known !== user.password) {
      // A new password signs out every other browser; this one stays (the server renews it).
      state.sessions = state.sessions.filter((s) => s.userId !== user.id || s.id === currentId)
    }
    state.passwords[user.id] = user.password
    const counted = counts[user.id] ?? 0
    if (state.counted[user.id] !== undefined && counted < (state.counted[user.id] ?? 0)) {
      // An administrator signed the user out (or disabled them, or set their password):
      // keep this tab's session if it is theirs and still counted, and the most recent others.
      const theirs = state.sessions
        .filter((s) => s.userId === user.id)
        .sort(
          (a, b) =>
            Number(b.id === currentId) - Number(a.id === currentId) || b.lastSeenAt - a.lastSeenAt,
        )
      const keep = new Set(theirs.slice(0, counted).map((s) => s.id))
      state.sessions = state.sessions.filter((s) => s.userId !== user.id || keep.has(s.id))
    }
  }
  const me = state.sessions.find((s) => s.id === currentId)
  // The request itself counts as use (the server keeps it to within about a minute).
  if (me) me.lastSeenAt = now
  writeCounts(db, state)
  return state
}

function sessionInfo(session: MockBrowserSession, currentId: string | undefined): SessionInfo {
  return {
    id: session.id,
    current: session.id === currentId,
    createdAt: new Date(session.createdAt).toISOString(),
    lastSeenAt: new Date(session.lastSeenAt).toISOString(),
    expiresAt: new Date(expiresAt(session)).toISOString(),
    ip: session.ip,
    userAgent: session.userAgent,
  }
}

/**
 * `PATCH /me/preferences` asks this first: a tweak makes the next save fail
 * before any answer, to show the change being undone.
 */
export function preferencesRefusal(db: MockDb): Response | undefined {
  const state = db.areas.personal as PersonalState | undefined
  if (!state || state.unreachable.preferences <= 0) return undefined
  state.unreachable.preferences -= 1
  return HttpResponse.error()
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  function signedIn(db: MockDb): { user: MockUser } | { error: Response } {
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    return { user }
  }

  function unreachable(state: PersonalState, what: 'preferences' | 'revoke'): boolean {
    if (state.unreachable[what] <= 0) return false
    state.unreachable[what] -= 1
    return true
  }

  return [
    http.get(
      `${base}/me/sessions`,
      route(({ request }) => {
        const db = kit.store.get()
        const found = signedIn(db)
        if ('error' in found) return found.error
        const state = settleSessions(db, request)
        if (state.unreachable.list) {
          // The service goes out of reach with this request, until `server-back`.
          state.unreachable.list = false
          db.serverDownUntil = Number.MAX_SAFE_INTEGER
          return HttpResponse.error()
        }
        const currentId = state.current?.id
        const items = state.sessions
          .filter((s) => s.userId === found.user.id)
          // Newest sign-in first, as the server lists them.
          .sort((a, b) => Number(b.id) - Number(a.id))
          .map((s) => sessionInfo(s, currentId))
        return HttpResponse.json<SessionList>({ items })
      }),
    ),

    http.delete(
      `${base}/me/sessions`,
      route(({ request }) => {
        const db = kit.store.get()
        const found = signedIn(db)
        if ('error' in found) return found.error
        const { user } = found
        const state = settleSessions(db, request)
        if (unreachable(state, 'revoke')) return HttpResponse.error()
        const before = state.sessions.length
        state.sessions = state.sessions.filter(
          (s) => s.userId !== user.id || s.id === state.current?.id,
        )
        const count = before - state.sessions.length
        writeCounts(db, state)
        kit.audit(db, {
          actor: user,
          action: 'auth.sessions_revoke',
          message: '{actor} signed {target} out of every browser.',
          args: { actor: user.username, target: user.username },
          targetType: 'user',
          targetId: user.id,
        })
        return HttpResponse.json<Count>({ count })
      }),
    ),

    http.delete(
      `${base}/me/sessions/:id`,
      route(({ params, request }) => {
        const db = kit.store.get()
        const found = signedIn(db)
        if ('error' in found) return found.error
        const { user } = found
        const state = settleSessions(db, request)
        if (unreachable(state, 'revoke')) return HttpResponse.error()
        const id = String(params.id)
        // As the server: an id that is not a positive number, another user's or a
        // session already ended are all just not found.
        const session = /^\d+$/.test(id.trim())
          ? state.sessions.find((s) => s.id === id.trim() && s.userId === user.id)
          : undefined
        if (!session) return kit.problem(404, 'not_found')
        state.sessions = state.sessions.filter((s) => s.id !== session.id)
        kit.audit(db, {
          actor: user,
          action: 'auth.session_revoke',
          message: '{actor} signed out one of their browsers.',
          args: { actor: user.username },
          targetType: 'session',
          targetId: session.id,
        })
        if (session.id === state.current?.id) {
          // This browser: signed out, with a new pre-session (and CSRF token).
          state.current = null
          db.session.state = 'anonymous'
          db.session.userId = null
          db.session.elevatedUntil = 0
          kit.rotate(db)
        }
        writeCounts(db, state)
        return new HttpResponse(null, { status: 204 })
      }),
    ),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /**
   * The list of browsers can't be loaded: the service goes out of reach as
   * the list is asked for, and every request fails (the website's tries, its
   * checks whether the service is back, Try again) until `server-back`.
   */
  'sessions-unreachable': (db) => {
    personalState(db).unreachable.list = true
  },
  /** The next sign-out of a browser doesn't reach the server. */
  'session-revoke-unreachable': (db) => {
    personalState(db).unreachable.revoke = 1
  },
  /** The next notification choice doesn't reach the server. */
  'preferences-unreachable': (db) => {
    personalState(db).unreachable.preferences = 1
  },
  /** A sign-in from an unknown program, without a user agent, and one that expires soon. */
  'sessions-odd': (db) => {
    const state = personalState(db)
    const userId = signedInHere(db)
    if (!userId) return
    const now = Date.now()
    state.sessions.push(
      {
        id: String(state.nextId++),
        userId,
        createdAt: now - 2 * day,
        lastSeenAt: now - 2 * day + 10 * minute,
        ip: '198.51.100.77',
        userAgent: 'python-requests/2.32.3',
      },
      {
        id: String(state.nextId++),
        userId,
        createdAt: now - 29 * day,
        lastSeenAt: now - 3 * day,
        ip: null,
        userAgent: null,
      },
    )
    writeCounts(db, state)
  },
}
