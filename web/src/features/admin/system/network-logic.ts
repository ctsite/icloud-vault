/**
 * The network form's rules, apart from the page so they can be tested: what
 * changed, what to check before sending, which input a server code is about,
 * and whether this page must move to a new address after applying.
 */
import type { NetworkSettings, NetworkView } from '@/api/types'

/** The form's values: ports as typed. */
export interface NetworkDraft {
  httpPort: string
  httpsEnabled: boolean
  httpsPort: string
  certificatePath: string
  privateKeyPath: string
  redirectHttpToHttps: boolean
}

export type DraftField = keyof NetworkDraft

export const draftFields: readonly DraftField[] = [
  'httpPort',
  'httpsEnabled',
  'httpsPort',
  'certificatePath',
  'privateKeyPath',
  'redirectHttpToHttps',
]

export function draftOf(settings: NetworkSettings): NetworkDraft {
  return {
    httpPort: String(settings.httpPort),
    httpsEnabled: settings.httpsEnabled,
    httpsPort: String(settings.httpsPort),
    certificatePath: settings.certificatePath ?? '',
    privateKeyPath: settings.privateKeyPath ?? '',
    redirectHttpToHttps: settings.redirectHttpToHttps,
  }
}

/** The fields that differ from what is stored. */
export function changedFields(draft: NetworkDraft, stored: NetworkSettings): DraftField[] {
  const saved = draftOf(stored)
  return draftFields.filter((field) => {
    const a = draft[field]
    const b = saved[field]
    return typeof a === 'string' && typeof b === 'string' ? a.trim() !== b.trim() : a !== b
  })
}

/** A port as typed: a whole number from 1 to 65535, or null. */
export function parsePort(text: string): number | null {
  const trimmed = text.trim()
  if (!/^\d{1,5}$/.test(trimmed)) return null
  const port = Number(trimmed)
  return port >= 1 && port <= 65_535 ? port : null
}

export type DraftProblem = 'port_invalid' | 'ports_equal' | 'path_required' | 'path_not_absolute'

/** What the server would refuse anyway, found before sending (the server checks again). */
export function draftProblems(draft: NetworkDraft): Partial<Record<DraftField, DraftProblem>> {
  const out: Partial<Record<DraftField, DraftProblem>> = {}
  const http = parsePort(draft.httpPort)
  if (http === null) out.httpPort = 'port_invalid'
  if (draft.httpsEnabled) {
    const https = parsePort(draft.httpsPort)
    if (https === null) out.httpsPort = 'port_invalid'
    else if (https === http) out.httpsPort = 'ports_equal'
    for (const field of ['certificatePath', 'privateKeyPath'] as const) {
      const path = draft[field].trim()
      if (path === '') out[field] = 'path_required'
      else if (!path.startsWith('/')) out[field] = 'path_not_absolute'
    }
  }
  return out
}

/** The whole object for `PUT /settings/network`: the stored settings with the form's changes. */
export function settingsFrom(draft: NetworkDraft, stored: NetworkSettings): NetworkSettings {
  const path = (text: string) => (text.trim() === '' ? null : text.trim())
  return {
    ...stored,
    httpPort: parsePort(draft.httpPort) ?? stored.httpPort,
    httpsEnabled: draft.httpsEnabled,
    httpsPort: parsePort(draft.httpsPort) ?? stored.httpsPort,
    certificatePath: path(draft.certificatePath),
    privateKeyPath: path(draft.privateKeyPath),
    redirectHttpToHttps: draft.httpsEnabled && draft.redirectHttpToHttps,
  }
}

/**
 * The input a certificate problem is about. The server reports a key that
 * does not match on the certificate field; the page marks the key, as the
 * person has to replace one of the two and the key is the usual suspect.
 */
export function certificateInput(
  code: string,
  field: string | undefined,
): 'certificatePath' | 'privateKeyPath' {
  if (code.startsWith('tls.key_')) return 'privateKeyPath'
  return field === 'privateKeyPath' ? 'privateKeyPath' : 'certificatePath'
}

/** The environment variable that fixes a field (`overriddenByEnvironment`). */
export function environmentVariable(field: DraftField): string {
  switch (field) {
    case 'httpPort':
      return 'ICV_HTTP_PORT'
    case 'httpsEnabled':
      return 'ICV_HTTPS'
    case 'httpsPort':
      return 'ICV_HTTPS_PORT'
    case 'certificatePath':
      return 'ICV_TLS_CERT'
    case 'privateKeyPath':
      return 'ICV_TLS_KEY'
    case 'redirectHttpToHttps':
      return 'ICV_HTTPS_REDIRECT'
  }
}

export interface AfterApply {
  /**
   * The address to show, when the addresses changed: a new one with this
   * page's scheme if there is one (the sign-in cookie is not shared between
   * HTTP and HTTPS, so another scheme means signing in again), else the first
   * new one.
   */
  newAddress: string | null
  /** The connection this page uses closes: move to `newAddress`. */
  move: boolean
}

/**
 * After a successful apply: the old listener answers this one request and
 * closes when its port changed (or HTTPS went off, or plain HTTP now
 * redirects). Then this page can only go on at the new address. The ports
 * are compared as the server sees them (inside the container), so this
 * also holds behind a port mapping.
 */
export function afterApply(before: NetworkView, after: NetworkView, protocol: string): AfterApply {
  const changed = before.urls.join(' ') !== after.urls.join(' ')
  const fresh = after.urls.filter((url) => !before.urls.includes(url))
  const sameScheme = fresh.find((url) => url.startsWith(`${protocol}//`))
  const newAddress = changed ? (sameScheme ?? fresh[0] ?? after.urls[0] ?? null) : null
  let closed: boolean
  if (protocol === 'https:') {
    closed = !after.effective.https || after.effective.https.port !== before.effective.https?.port
  } else {
    closed =
      after.effective.http?.port !== before.effective.http?.port ||
      (after.effective.redirectHttpToHttps && !before.effective.redirectHttpToHttps)
  }
  return { newAddress, move: closed && newAddress !== null }
}

/** The new address with this page's path, to move there. */
export function movedLocation(address: string, current: { pathname: string; search: string }) {
  const url = new URL(address)
  url.pathname = current.pathname
  url.search = current.search
  return url.toString()
}

/** The common name in a distinguished name (`CN=Example CA, O=…` → `Example CA`), else all of it. */
export function commonName(dn: string): string {
  const match = /(?:^|,\s*)CN=([^,]+)/.exec(dn)
  return match?.[1]?.trim() ?? dn
}
