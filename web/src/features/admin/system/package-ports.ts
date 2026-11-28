/**
 * The network page's rules when the QNAP package runs the service (the
 * ports are changed through its manager, which creates the container
 * again): apart from the page so they can be tested. What the fields
 * start from, what changed, what the NAS side does, the addresses before
 * and after, whether this page has to move, and how long the website is
 * away.
 */
import type {
  NetworkView,
  PackageNetwork,
  PackagePorts,
  PortChange,
  PortField,
  PortSet,
} from '@/api/types'

import { parsePort } from './network-logic'

export type PackageMode =
  /** Not installed by the package: the page as it always was. */
  | { kind: 'none' }
  /** The package's manager cannot change ports: the fields are locked. */
  | { kind: 'locked'; requiredPackage: string | null }
  /** The ports are changed through the manager; `network` is null when it did not answer. */
  | { kind: 'editable'; network: PackagePorts | null }

export function packageMode(view: NetworkView, pkg: PackageNetwork | undefined): PackageMode {
  if (!view.installedByPackage || !pkg) return { kind: 'none' }
  if (!pkg.reachable) return { kind: 'editable', network: null }
  if (!pkg.canChangePorts) return { kind: 'locked', requiredPackage: pkg.requiredPackage }
  return { kind: 'editable', network: pkg.network }
}

/** The two ports the fields show: what the package says, else what listens. */
export function packagePorts(
  view: NetworkView,
  network: PackagePorts | null,
): { http: number; https: number } {
  return {
    http: network?.httpPort ?? view.effective.http?.port ?? view.settings.httpPort,
    https: network?.httpsPort ?? view.effective.https?.port ?? view.settings.httpsPort,
  }
}

/** The ports asked for, when they are valid and differ from `base`; null otherwise. */
export function wantedPorts(
  draft: { httpPort: string; httpsPort: string },
  base: { http: number; https: number },
): { http: number; https: number } | null {
  const http = parsePort(draft.httpPort)
  const https = parsePort(draft.httpsPort)
  if (http === null || https === null) return null
  if (http === base.http && https === base.https) return null
  return { http, https }
}

/** Which of the two ports a change is about. */
export type ChangedPorts = 'http' | 'https' | 'both'

export function changedPorts(
  wanted: { http: number; https: number },
  base: { http: number; https: number },
): ChangedPorts {
  const http = wanted.http !== base.http
  const https = wanted.https !== base.https
  return http && https ? 'both' : http ? 'http' : 'https'
}

/** The NAS side of a port (`null` with its own address). */
export function nasPort(network: PackagePorts | PortSet, field: PortField): number | null {
  return field === 'httpPort' ? network.nasHttpPort : network.nasHttpsPort
}

/** Whether the NAS side of `field` follows a change: it was the same number. */
export function nasFollows(network: PackagePorts, field: PortField): boolean {
  return network.mode === 'nas' && nasPort(network, field) === network[field]
}

/** The port people use for `field`: the NAS side with its address, else the port itself. */
export function publicPort(network: PackagePorts | null, ports: PortSet, field: PortField): number {
  if (network?.mode === 'nas') return nasPort(ports, field) ?? ports[field]
  return ports[field]
}

/** An address with another port; none for the scheme's own (80, 443). */
export function withPort(address: string, port: number): string {
  const url = new URL(address)
  const own = url.protocol === 'https:' ? 443 : 80
  url.port = port === own ? '' : String(port)
  return url.toString()
}

export interface PortsMove {
  /** The address the change is about (HTTPS when its port changes), before and after. */
  before: string
  after: string
  /** A port people use changes. */
  addressChanges: boolean
  /** This page's address after the change, when it differs from now (the page moves there). */
  pageAfter: string | null
}

function portOf(url: URL): number {
  if (url.port) return Number(url.port)
  return url.protocol === 'https:' ? 443 : 80
}

/**
 * The addresses of a change from `from` to `to`: the one the change is
 * about (HTTPS when its port changes, else HTTP), and whether this page,
 * at `location`, has to move. The page moves only when it came in on the
 * port people use for its own scheme and that port changes; behind
 * anything else (a reverse proxy, another mapping) its address stays, and
 * it waits for the old address to answer again.
 */
export function portsMove(
  view: NetworkView,
  network: PackagePorts | null,
  from: PortSet,
  to: PortSet,
  location: { href: string },
): PortsMove {
  const page = new URL(location.href)
  const aboutHttps = from.httpsPort !== to.httpsPort
  const field: PortField = aboutHttps ? 'httpsPort' : 'httpPort'
  const scheme = aboutHttps ? 'https:' : 'http:'
  const listed = view.urls.find((u) => new URL(u).protocol === scheme)
  const base = listed ?? `${scheme}//${page.hostname}/`
  const before = withPort(base, publicPort(network, from, field))
  const after = withPort(base, publicPort(network, to, field))
  const addressChanges =
    publicPort(network, from, 'httpPort') !== publicPort(network, to, 'httpPort') ||
    publicPort(network, from, 'httpsPort') !== publicPort(network, to, 'httpsPort')
  const pageField: PortField = page.protocol === 'https:' ? 'httpsPort' : 'httpPort'
  const pageNow = publicPort(network, from, pageField)
  const pageNew = publicPort(network, to, pageField)
  const cameStraightIn = portOf(page) === pageNow
  let pageAfter: string | null = null
  if (cameStraightIn && pageNew !== pageNow) {
    const moved = new URL(page.href)
    moved.port = pageNew === (page.protocol === 'https:' ? 443 : 80) ? '' : String(pageNew)
    pageAfter = moved.toString()
  }
  return { before, after, addressChanges, pageAfter }
}

/** How long the website is away while the package creates the container again (§7.7's table). */
export type Outage = 'half_minute' | 'minute' | 'minutes'

export function outage(network: PackagePorts | null): Outage {
  if (network?.mode !== 'own') return 'half_minute'
  return network.addressing === 'dhcp' ? 'minutes' : 'minute'
}

/** The expected outage in seconds, for the progress bar. */
export function outageSeconds(o: Outage): number {
  switch (o) {
    case 'half_minute':
      return 30
    case 'minute':
      return 60
    case 'minutes':
      return 120
  }
}

/** A change still under way. */
export function underWay(change: PortChange | null | undefined): change is PortChange {
  return change?.state === 'starting' || change?.state === 'moving'
}

/** How long a finished change's outcome stays on the page. */
export const outcomeShownMs = 15 * 60_000

/** A finished change recent enough to show its outcome. */
export function recentOutcome(change: PortChange | null | undefined, now: number): boolean {
  const finishedAt = change?.finishedAt
  if (!finishedAt || change.state === 'starting' || change.state === 'moving') return false
  return now - Date.parse(finishedAt) < outcomeShownMs
}

/** The moving panel's steps: which one is current (0–3). */
export function moveStep(change: PortChange, away: boolean): number {
  // Away, the container is being created again, whatever was last heard.
  if (away) return 2
  if (change.state === 'starting') return 1
  if (change.state === 'moving') return 2
  return 4
}

/**
 * Whether `address` answers: a request for its health check that the
 * browser may make to another port of this host (`no-cors`, so only that
 * something answered is known).
 */
export async function answers(address: string, timeoutMs = 2_500): Promise<boolean> {
  const controller = new AbortController()
  const timer = window.setTimeout(() => controller.abort(), timeoutMs)
  try {
    await fetch(new URL('/api/v1/health', address), {
      mode: 'no-cors',
      cache: 'no-store',
      credentials: 'omit',
      signal: controller.signal,
    })
    return true
  } catch {
    return false
  } finally {
    window.clearTimeout(timer)
  }
}
