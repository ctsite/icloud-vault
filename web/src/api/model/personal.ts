/**
 * The signed-in user's own browsers and notification choices (the "The
 * signed-in user" section of docs/api.md). The server implements these
 * endpoints; the types follow its OpenAPI description
 * (src/api/generated/server.ts, checked in compat.ts). Nothing is added.
 */

/** One of the user's own sessions: a browser signed in as them (the server's `SessionInfo`). */
export interface SessionInfo {
  /** Opaque; the server's ids are numbers written as strings. */
  id: string
  /** This browser's session. */
  current: boolean
  /** When the browser signed in. */
  createdAt: string
  /** The last request, kept to within about a minute. */
  lastSeenAt: string
  /** When it is signed out unless used before then (7 days after the last use, 30 after signing in at most). */
  expiresAt: string
  /** The address it signed in from, as the server saw it (behind a trusted proxy, the client's). */
  ip: string | null
  /** The browser's `User-Agent`, cut at 256 characters. */
  userAgent: string | null
}

/** The user's sessions, the current one included, newest sign-in first (the server's `SessionList`). */
export interface SessionList {
  items: SessionInfo[]
}

/** The notification kinds a user may turn on or off (`preferences.notifications`). */
export type NotificationKind = 'accountProblems' | 'syncReports' | 'system'

/**
 * The body that changes the notification choices (`PATCH /me/preferences`).
 * The server replaces `notifications` as a whole and gives a kind left out
 * its default, so all three are always sent.
 */
export interface NotificationPreferencesUpdate {
  notifications: Record<NotificationKind, boolean>
}
