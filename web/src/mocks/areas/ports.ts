/**
 * Mock handlers: the ports through the QNAP package (docs/api/system.md,
 * "Ports through the QNAP package"), as the server answers them with a
 * package's manager behind it (crates/icv-server/src/ports.rs).
 *
 * A change follows the clock from when it was asked for: 0.8 s starting
 * (the syncs pause), 2.2 s moving while the service still answers, then
 * the service is away (`db.serverDownUntil`) for 4 s while the "package"
 * creates the container again, then it is final. With the tweak
 * `qpkg-hold` it stays away (for pictures of the panel). The page of the
 * mock never moves to another address: the mock's ports are not the
 * preview's, so the page waits for its own address to answer again.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockDb, MockUser } from '../db'
import type { MockKit } from '../kit'

import { systemState } from './system'

import type {
  PackageNetwork,
  PackagePorts,
  PortChange,
  PortCheck,
  PortFailure,
  PortField,
  PortProblem,
  PortSet,
  UserSummary,
} from '@/api/types'

/** The server's English messages this area sends. */
export const portsText = {
  notPackaged:
    'This installation was not set up by the QNAP package; change the ports where the container is made.',
  unsupported: 'To change the ports, upgrade the QNAP package first.',
  unreachable:
    "The QNAP package can't be reached, so the port did not change. Make sure the NAS's management page opens, then press Apply again.",
  busy: 'The QNAP package is busy with another task (an upgrade, for example), so the port did not change. Press Apply again when it is done.',
  unchanged: 'Both ports are as they are now.',
  unavailable: 'The port did not change. See the field for the reason.',
  nasPortInUse: 'Something on the NAS uses port {port}. Choose another port.',
  nasPortReserved:
    'The NAS keeps the ports below {min} for itself. Choose one from {min} to {max}.',
  portInvalid: 'Use a port between 1 and 65535.',
  portsEqual: 'HTTP and HTTPS need different ports.',
  auditChange: '{actor} asked the QNAP package to change the ports.',
  auditChanged: 'The QNAP package changed the ports.',
  auditRolledBack: 'The QNAP package switched back to the previous ports.',
} as const

const second = 1000
/** When a change moves on, from when it was asked for. */
export const portsTimeline = {
  moving: 0.8 * second,
  away: 3 * second,
  back: 7 * second,
} as const

interface MockChange {
  id: string
  from: PortSet
  to: PortSet
  startedAt: number
  startedBy: UserSummary | null
  /** How it ends: null succeeds; `cancelled` never starts. */
  failure: PortFailure | null
  /** Stays away until the page is closed (pictures). */
  hold: boolean
  settled: boolean
  /** Finished before the page opened (a tweak). */
  finishedAt?: number
}

export interface PackageState {
  reachable: boolean
  canChangePorts: boolean
  managerVersion: string
  requiredPackage: string | null
  network: PackagePorts
  taken: { port: number; by: 'qts' | 'container' | 'program'; name: string | null }[]
  busy: boolean
  /** How the next change ends (null: it succeeds). */
  failure: PortFailure | null
  hold: boolean
  change: MockChange | null
}

const nasPorts: PackagePorts = {
  mode: 'nas',
  addressing: null,
  httpPort: 8484,
  httpsPort: 8485,
  nasHttpPort: 8484,
  nasHttpsPort: 8485,
  minPort: 1,
  maxPort: 65535,
  minNasPort: 1024,
}

function packageState(db: MockDb): PackageState | null {
  return systemState(db).package ?? null
}

function portsOf(n: PackagePorts): PortSet {
  return {
    httpPort: n.httpPort,
    httpsPort: n.httpsPort,
    nasHttpPort: n.nasHttpPort,
    nasHttpsPort: n.nasHttpsPort,
  }
}

/** The network after the service's ports become `http` and `https` (the protocol's rule). */
function after(n: PackagePorts, http: number, https: number): PortSet {
  const follow = (service: number, nas: number | null, value: number) =>
    n.mode === 'nas' && nas === service ? value : nas
  return {
    httpPort: http,
    httpsPort: https,
    nasHttpPort: follow(n.httpPort, n.nasHttpPort, http),
    nasHttpsPort: follow(n.httpsPort, n.nasHttpsPort, https),
  }
}

function check(p: PackageState, http: number, https: number): PortCheck {
  const n = p.network
  const problems: Partial<Record<PortField, PortProblem>> = {}
  const fields: [PortField, number, number, number | null][] = [
    ['httpPort', http, n.httpPort, n.nasHttpPort],
    ['httpsPort', https, n.httpsPort, n.nasHttpsPort],
  ]
  for (const [field, value, current, nas] of fields) {
    if (value === current) continue
    if (value < 1 || value > 65_535) {
      problems[field] = { code: 'out_of_range', min: 1, max: 65_535 }
      continue
    }
    if (n.mode !== 'nas' || nas !== current) continue
    if (value < n.minNasPort) {
      problems[field] = { code: 'reserved', min: n.minNasPort, max: 65_535 }
      continue
    }
    const taken = p.taken.find((t) => t.port === value)
    if (taken) problems[field] = { code: 'in_use', by: taken.by, name: taken.name }
  }
  if (http === https && !problems.httpsPort) problems.httpsPort = { code: 'same' }
  const to = after(n, http, https)
  const addressChanges =
    n.mode === 'nas'
      ? to.nasHttpPort !== n.nasHttpPort || to.nasHttpsPort !== n.nasHttpsPort
      : http !== n.httpPort || https !== n.httpsPort
  return {
    ok: Object.keys(problems).length === 0,
    problems,
    result: { ...to, addressChanges },
  }
}

function iso(ms: number | null): string | null {
  return ms === null ? null : new Date(ms).toISOString()
}

function finalAt(c: MockChange): number | null {
  if (c.finishedAt !== undefined) return c.finishedAt
  if (c.failure?.reason === 'cancelled') return c.startedAt + portsTimeline.moving
  if (c.hold) return null
  return c.startedAt + portsTimeline.back
}

function changeView(c: MockChange, now: number): PortChange {
  const done = finalAt(c)
  const cancelled = c.failure?.reason === 'cancelled'
  const final = done !== null && now >= done
  const state: PortChange['state'] = final
    ? c.failure === null
      ? 'succeeded'
      : cancelled
        ? 'not_started'
        : 'rolled_back'
    : now < c.startedAt + portsTimeline.moving
      ? 'starting'
      : 'moving'
  const stopped = cancelled ? null : c.startedAt + portsTimeline.away
  const stoppedAt = stopped !== null && now >= stopped ? stopped : null
  const restartedAt = final && !cancelled ? done : null
  const at = (ms: number) => new Date(ms).toISOString().replace(/\.\d+Z$/, 'Z')
  const log = [`${at(c.startedAt)} Asked the QNAP package to change the ports`]
  if (stoppedAt !== null) log.push(`${at(stoppedAt)} Stopped the container`)
  if (final) {
    log.push(
      state === 'succeeded'
        ? `${at(done)} The new container is healthy`
        : cancelled
          ? `${at(done)} The port change did not start (cancelled); nothing changed`
          : `${at(done)} Put the old container back`,
    )
  }
  return {
    id: c.id,
    state,
    step: state === 'moving' ? (stoppedAt === null ? 'stop' : 'start') : null,
    from: c.from,
    to: c.to,
    startedAt: new Date(c.startedAt).toISOString(),
    startedBy: c.startedBy,
    stoppedAt: iso(stoppedAt),
    restartedAt: iso(restartedAt),
    finishedAt: final ? iso(done) : null,
    downSeconds:
      stoppedAt !== null && restartedAt !== null
        ? Math.round((restartedAt - stoppedAt) / second)
        : null,
    pausedSyncs: 0,
    failure: final ? c.failure : null,
    log,
  }
}

function notifyAdmins(db: MockDb, kind: string, severity: 'success' | 'error', c: MockChange) {
  const ports = kind === 'network.ports_changed' ? c.to : c.from
  for (const u of db.users.filter((x) => x.role === 'admin' || x.role === 'super_admin')) {
    db.nextId += 1
    db.notifications.push({
      id: `n_${db.nextId}`,
      userId: u.id,
      kind,
      severity,
      needsAction: false,
      createdAt: Date.now(),
      readAt: null,
      accountId: null,
      params: { http: ports.httpPort, https: ports.httpsPort },
      link: { kind: 'system', section: 'network' },
    })
  }
}

/** The service's own ports follow the package's (its variables override the stored ones). */
function takePackagePorts(db: MockDb, ports: PortSet) {
  const s = systemState(db)
  s.network.overrides = {
    ...s.network.overrides,
    httpPort: ports.httpPort,
    httpsPort: ports.httpsPort,
  }
  s.network.running = { ...s.network.running, httpPort: ports.httpPort, httpsPort: ports.httpsPort }
}

/**
 * Brings a change up to `now`: the service goes away while the container
 * is created again, and the change is recorded once when final.
 */
export function settlePorts(db: MockDb, kit: MockKit | null, now = Date.now()): void {
  const p = packageState(db)
  const c = p?.change
  if (!p || !c || c.settled) return
  const away = c.startedAt + portsTimeline.away
  const done = finalAt(c)
  const cancelled = c.failure?.reason === 'cancelled'
  if (!cancelled && now >= away && (done === null || now < done)) {
    const until = done ?? Number.MAX_SAFE_INTEGER
    if (db.serverDownUntil < until) db.serverDownUntil = until
  }
  if (done === null || now < done) return
  c.settled = true
  if (c.failure === null) {
    p.network = { ...p.network, ...c.to }
    takePackagePorts(db, c.to)
    kit?.audit(db, {
      actor: null,
      action: 'network.ports_changed',
      message: portsText.auditChanged,
      args: {},
      detail: { change: c.id, outcome: 'succeeded' },
    })
    notifyAdmins(db, 'network.ports_changed', 'success', c)
  } else {
    kit?.audit(db, {
      actor: null,
      action: 'network.ports_rolled_back',
      message: portsText.auditRolledBack,
      args: {},
      detail: { change: c.id, outcome: cancelled ? 'not_started' : 'rolled_back' },
    })
    notifyAdmins(db, 'network.ports_rolled_back', 'error', c)
  }
}

export function packageView(db: MockDb, now = Date.now()): PackageNetwork | null {
  const p = packageState(db)
  if (!p) return null
  const change = p.change ? changeView(p.change, now) : null
  if (!p.reachable) {
    return {
      reachable: false,
      canChangePorts: false,
      managerVersion: null,
      requiredPackage: null,
      network: null,
      change,
    }
  }
  return {
    reachable: true,
    canChangePorts: p.canChangePorts,
    managerVersion: p.managerVersion,
    requiredPackage: p.canChangePorts ? null : p.requiredPackage,
    network: p.canChangePorts ? p.network : null,
    change,
  }
}

/** The port people use for each listener (the NAS side with its address). */
export function packagePublicPorts(db: MockDb): { http: number; https: number } | null {
  const p = packageState(db)
  if (!p) return null
  const n = p.network
  return n.mode === 'nas'
    ? { http: n.nasHttpPort ?? n.httpPort, https: n.nasHttpsPort ?? n.httpsPort }
    : { http: n.httpPort, https: n.httpsPort }
}

function readPorts(body: unknown): { httpPort: number; httpsPort: number } | null {
  if (typeof body !== 'object' || body === null) return null
  const b = body as Record<string, unknown>
  const port = (v: unknown) => typeof v === 'number' && Number.isInteger(v) && v >= 0 && v <= 65_535
  if (Object.keys(b).some((k) => k !== 'httpPort' && k !== 'httpsPort')) return null
  if (!port(b.httpPort) || !port(b.httpsPort)) return null
  return { httpPort: b.httpPort as number, httpsPort: b.httpsPort as number }
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route, store } = kit

  function admin(): { db: MockDb; user: MockUser } | Response {
    const db = store.get()
    const user = kit.signedIn(db)
    if (!user) return kit.problem(401, 'auth.unauthenticated')
    if (!kit.isAdmin(user)) return kit.problem(403, 'auth.forbidden')
    return { db, user }
  }

  function packaged(db: MockDb): PackageState | Response {
    const p = packageState(db)
    if (!p) return kit.problem(409, 'network.not_packaged', { message: portsText.notPackaged })
    return p
  }

  function ready(p: PackageState): Response | null {
    if (!p.reachable) {
      return kit.problem(503, 'network.manager_unreachable', { message: portsText.unreachable })
    }
    if (!p.canChangePorts) {
      return kit.problem(409, 'network.ports_unsupported', { message: portsText.unsupported })
    }
    return null
  }

  function unavailable(field: PortField, code: string, message: string, args = {}): Response {
    return HttpResponse.json(
      {
        type: 'about:blank',
        title: portsText.unavailable,
        status: 409,
        code: 'network.port_unavailable',
        message: portsText.unavailable,
        args: {},
        fields: { [field]: { code, message, args } },
      },
      { status: 409, headers: { 'Content-Type': 'application/problem+json' } },
    )
  }

  return [
    http.get(
      `${base}/settings/network/package`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        settlePorts(found.db, kit)
        const p = packaged(found.db)
        if (p instanceof Response) return p
        return HttpResponse.json(packageView(found.db))
      }),
    ),

    http.post(
      `${base}/settings/network/ports/check`,
      route(async ({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        const p = packaged(found.db)
        if (p instanceof Response) return p
        const refused = ready(p)
        if (refused) return refused
        const body = readPorts(await kit.readJson(request))
        if (!body) return kit.problem(422, 'validation.failed')
        return HttpResponse.json(check(p, body.httpPort, body.httpsPort))
      }),
    ),

    http.post(
      `${base}/settings/network/ports`,
      route(async ({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user } = found
        settlePorts(db, kit)
        const p = packaged(db)
        if (p instanceof Response) return p
        const refused = ready(p)
        if (refused) return refused
        const body = readPorts(await kit.readJson(request))
        if (!body) return kit.problem(422, 'validation.failed')
        if (p.busy || (p.change && !p.change.settled)) {
          return kit.problem(409, 'network.manager_busy', { message: portsText.busy })
        }
        if (body.httpPort === p.network.httpPort && body.httpsPort === p.network.httpsPort) {
          return kit.problem(409, 'network.ports_unchanged', { message: portsText.unchanged })
        }
        const c = check(p, body.httpPort, body.httpsPort)
        const problem = (['httpPort', 'httpsPort'] as const)
          .map((f) => [f, c.problems[f]] as const)
          .find(([, x]) => x)
        if (problem) {
          const [field, x] = problem
          const port = field === 'httpPort' ? body.httpPort : body.httpsPort
          switch (x?.code) {
            case 'in_use':
              return unavailable(field, 'network.nas_port_in_use', portsText.nasPortInUse, {
                port,
                by: x.by,
                name: x.name,
              })
            case 'reserved':
              return unavailable(field, 'network.nas_port_reserved', portsText.nasPortReserved, {
                min: x.min,
                max: x.max,
              })
            case 'same':
              return unavailable(field, 'network.ports_equal', portsText.portsEqual)
            default:
              return unavailable(field, 'network.port_invalid', portsText.portInvalid)
          }
        }
        const now = Date.now()
        p.change = {
          id: `p${now}`,
          from: portsOf(p.network),
          to: after(p.network, body.httpPort, body.httpsPort),
          startedAt: now,
          startedBy: kit.summary(user),
          failure: p.failure,
          hold: p.hold,
          settled: false,
        }
        kit.audit(db, {
          actor: user,
          action: 'network.ports_change',
          message: portsText.auditChange,
          args: { actor: user.displayName },
          detail: { change: p.change.id },
        })
        return HttpResponse.json(changeView(p.change, now), { status: 202 })
      }),
    ),

    http.get(
      `${base}/settings/network/ports/:id`,
      route(({ params }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db } = found
        settlePorts(db, kit)
        if (Date.now() < db.serverDownUntil) return HttpResponse.error()
        const p = packageState(db)
        if (!p?.change || p.change.id !== params.id) return kit.problem(404, 'not_found')
        return HttpResponse.json(changeView(p.change, Date.now()))
      }),
    ),
  ]
}

/** Installed by the QNAP package: the NAS's address, 8484 and 8485 on both sides, HTTPS from /certs. */
function installPackage(db: MockDb): PackageState {
  const s = systemState(db)
  if (s.package) return s.package
  s.package = {
    reachable: true,
    canChangePorts: true,
    managerVersion: '0.2.0',
    requiredPackage: null,
    network: { ...nasPorts },
    taken: [],
    busy: false,
    failure: null,
    hold: false,
    change: null,
  }
  s.network.stored = {
    ...s.network.stored,
    httpsEnabled: true,
    certificatePath: '/certs/photos.example.com/fullchain.pem',
    privateKeyPath: '/certs/photos.example.com/privkey.pem',
    redirectHttpToHttps: true,
  }
  s.network.running = { ...s.network.stored }
  s.network.runningCert = 'renewed'
  db.notifications = db.notifications.filter((n) => n.kind !== 'tls.expiring')
  takePackagePorts(db, portsOf(s.package.network))
  return s.package
}

function finished(db: MockDb, failure: PortFailure | null) {
  const p = installPackage(db)
  const now = Date.now()
  const from = portsOf(p.network)
  const to = after(p.network, p.network.httpPort, 9443)
  p.change = {
    id: `p${now - 120_000}`,
    from,
    to,
    startedAt: now - 120_000,
    startedBy: null,
    failure,
    hold: false,
    settled: true,
    finishedAt: now - 60_000,
  }
  if (!failure) {
    p.network = { ...p.network, ...to }
    takePackagePorts(db, to)
  }
}

const inUse: PortFailure = {
  reason: 'port_in_use',
  field: 'httpsPort',
  port: 9443,
  by: 'program',
  name: null,
  seconds: null,
  exitCode: null,
}

export const tweaks: Record<string, (db: MockDb) => void> = {
  /** Installed by the QNAP package, whose manager changes ports. */
  qpkg: (db) => void installPackage(db),
  /** The NAS's port for HTTPS was mapped on the QTS page (9000): it stays. */
  'qpkg-mapped': (db) => {
    const p = installPackage(db)
    p.network.nasHttpsPort = 9000
  },
  /** An address of its own (fixed), on 80 and 443. */
  'qpkg-own': (db) => {
    const p = installPackage(db)
    p.network = {
      ...p.network,
      mode: 'own',
      addressing: 'fixed',
      httpPort: 80,
      httpsPort: 443,
      nasHttpPort: null,
      nasHttpsPort: null,
    }
    takePackagePorts(db, portsOf(p.network))
  },
  /** A package from before port changes (0.1.0); 0.2.0 is out. */
  'qpkg-old': (db) => {
    const p = installPackage(db)
    p.canChangePorts = false
    p.managerVersion = '0.1.0'
    p.requiredPackage = '0.2.0'
  },
  /** The package's manager does not answer. */
  'qpkg-unreachable': (db) => {
    installPackage(db).reachable = false
  },
  /** The package is busy with another job. */
  'qpkg-busy': (db) => {
    installPackage(db).busy = true
  },
  /** On the NAS, the container homebridge publishes 8581 and QTS uses 8080. */
  'qpkg-taken': (db) => {
    const p = installPackage(db)
    p.taken.push(
      { port: 8581, by: 'container', name: 'homebridge' },
      { port: 8080, by: 'qts', name: null },
    )
  },
  /** The next change is switched back: another program took the port meanwhile. */
  'qpkg-rolled-back': (db) => {
    installPackage(db).failure = inUse
  },
  /** The next change never starts: the package cancels it. */
  'qpkg-refused': (db) => {
    installPackage(db).failure = {
      ...inUse,
      reason: 'cancelled',
      field: null,
      port: null,
      by: null,
    }
  },
  /** A change stays away (the container is being created again), for pictures. */
  'qpkg-hold': (db) => {
    installPackage(db).hold = true
  },
  /** The HTTPS port was changed to 9443 a minute ago. */
  'qpkg-was-changed': (db) => finished(db, null),
  /** A minute ago the package switched back from 9443 (another program took it). */
  'qpkg-was-rolled-back': (db) => finished(db, inUse),
}
