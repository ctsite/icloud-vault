/**
 * Mock handlers: instance settings, network and HTTPS, backup roots,
 * notification channels (docs/api/system.md). Settings and network answer
 * as the server does (crates/icv-server/src/routes/settings.rs, network.rs,
 * net/): the same status codes, error codes, messages and field names.
 * `requireTotp` and `usersMayLinkAccounts` live in the core state
 * (`db.settings`), the roots in `db.roots`; the rest is this area's state.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockDb, MockUser } from '../db'
import type { MockKit } from '../kit'

import { packagePublicPorts, settlePorts, type PackageState } from './ports'

import { systemMessages } from '@/api/model/system'
import type {
  BackupRoot,
  CertificateInfo,
  ChannelConfig,
  ChannelDeliveryList,
  ChannelInput,
  ChannelKind,
  ChannelSettings,
  ChannelSettingsInput,
  EffectiveNetwork,
  FileEntry,
  FileListing,
  InstanceSettings,
  InstanceSettingsUpdate,
  MessageArgs,
  NetworkProblem,
  NetworkSettings,
  NetworkView,
  Problem,
  SecuritySummary,
} from '@/api/types'

const day = 86_400_000

/** The server's English messages (crates/icv-server/messages.json) this area sends. */
export const serverText = {
  networkApplyFailed:
    'The new network settings could not be applied. The previous settings are still in use.',
  certificateInvalid: 'The certificate cannot be used. See the fields for the reason.',
  validationFailed: 'Some fields need fixing.',
  nameInvalid: 'Enter a name of 1 to 100 characters.',
  languageInvalid: 'Use a language tag such as en or zh-TW.',
  portInvalid: 'Use a port between 1 and 65535.',
  portsEqual: 'HTTP and HTTPS need different ports.',
  pathRequired: 'HTTPS needs a certificate file and a private key file.',
  pathNotAbsolute: 'Give the full path inside the container, starting with /.',
  redirectNeedsHttps: 'Turn on HTTPS before redirecting to it.',
  proxyInvalid: '{value} is not an address or a network.',
  portInUse: 'Port {port} is already in use. Choose another port or stop what uses it.',
  fileMissing: 'The file {path} does not exist.',
  fileNotPermitted: "The service may not read {path}. Check the file's owner and permissions.",
  notAFile: '{path} is not a file.',
  certificateMissing: 'No certificate was found in {path}. Use a PEM file.',
  keyMissing: 'No private key was found in {path}. Use a PEM file.',
  keyMismatch:
    'The private key does not belong to the certificate. Use the two files of the same pair.',
  certificateExpired: 'The certificate expired on {date}.',
  certificateVersion:
    'This is an X.509 version {version} certificate, which cannot be used. Issue a version 3 certificate (one with a subjectAltName extension).',
  certificateExplicitCurve:
    "The certificate's key spells out its elliptic curve instead of naming it, which browsers refuse. Make the key with a named curve (with OpenSSL: -pkeyopt ec_param_enc:named_curve).",
  certificateNotYetValid: 'The certificate is valid only from {date}.',
  tlsReloadFailed:
    'The changed certificate files cannot be used, so the previous certificate is still in use. Check the files.',
  auditSettings: '{actor} changed the setting {setting}.',
  auditNetworkApply: '{actor} applied new network settings.',
  auditNetworkApplyFailed: '{actor} tried network settings that could not be applied.',
} as const

/** A certificate the mock knows, by id; files point at one. */
interface MockCertificate {
  names: string[]
  issuer: string
  notBefore: number
  notAfter: number
  chainLength: number
  fingerprint: string
  /** X.509 version (3 when left out); only 3 can be used. */
  version?: number
  /** Its key spells out the elliptic curve instead of naming it. */
  explicitCurve?: boolean
}

type MockFile =
  | { kind: 'folder' }
  | { kind: 'cert'; cert: string; readable: boolean; sizeBytes: number; modifiedAt: number }
  | { kind: 'key'; cert: string; readable: boolean; sizeBytes: number; modifiedAt: number }
  | { kind: 'other'; readable: boolean; sizeBytes: number; modifiedAt: number }

interface MockChannel {
  id: string
  kind: ChannelKind
  name: string
  enabled: boolean
  /** Settings with their secrets (never sent back). */
  settings: Record<string, string | number | null>
  lastDelivery: { at: number; ok: boolean } | null
  /** What was sent through it, newest first. */
  deliveries?: {
    id: string
    notificationId: string | null
    userId: string | null
    test: boolean
    status: 'sent' | 'failed'
    error: string | null
    at: number
  }[]
}

interface SystemState {
  instance: { name: string; defaultLanguage: string | null }
  updateCheck: { automatic: boolean; includePrereleases: boolean }
  network: {
    stored: NetworkSettings
    /** What runs (the stored settings with the overrides). */
    running: NetworkSettings
    /** The certificate loaded when the settings were applied (files may have changed since). */
    runningCert: string | null
    overrides: Partial<NetworkSettings>
    problems: NetworkProblem[]
    /** Ports other programs on the host listen on. */
    portsInUse: number[]
  }
  certificates: Record<string, MockCertificate>
  files: Record<string, MockFile>
  /** Folders the chooser may show (`/data` and mounted certificate folders). */
  fileRoots: string[]
  /** Folders mounted into the container that could hold backups, with their disks. */
  mounts: {
    path: string
    totalBytes: number
    freeBytes: number
    writable: boolean
    /** A symbolic link, not a folder: the server answers `root.missing` for it. */
    link?: boolean
  }[]
  channels: MockChannel[]
  /** Users' choices for channels that are switched off (Me hides those). */
  parked: Record<string, MockUser['channels']>
  channelTestFails: boolean
  /** Answer the file chooser as the server does today: 404 (a tweak). */
  noFileChooser?: boolean
  /** Installed by the QNAP package (the `qpkg` tweaks; ports.ts). */
  package?: PackageState
}

function seed(now: number): SystemState {
  // Renewed every 90 days; the one in use has 12 days left.
  const expiring = now + 12 * day + 12 * 3_600_000
  return {
    instance: { name: 'Vault for iCloud', defaultLanguage: null },
    updateCheck: { automatic: true, includePrereleases: false },
    network: {
      stored: {
        httpPort: 8080,
        httpsEnabled: true,
        httpsPort: 8443,
        certificatePath: '/data/tls/fullchain.pem',
        privateKeyPath: '/data/tls/privkey.pem',
        redirectHttpToHttps: true,
        trustedProxies: [],
      },
      running: {
        httpPort: 8080,
        httpsEnabled: true,
        httpsPort: 8443,
        certificatePath: '/data/tls/fullchain.pem',
        privateKeyPath: '/data/tls/privkey.pem',
        redirectHttpToHttps: true,
        trustedProxies: [],
      },
      runningCert: 'current',
      overrides: {},
      problems: [],
      portsInUse: [5000, 5001, 8081],
    },
    certificates: {
      current: {
        names: ['photos.example.com', 'www.photos.example.com'],
        issuer: 'CN=Example CA, O=Example Trust',
        notBefore: expiring - 90 * day,
        notAfter: expiring,
        chainLength: 2,
        fingerprint: '3f9a1c0e7b52d48e6a1f0c9d2b7e45a8c3d6f1e0b9a7c5d3e1f2a4b6c8d0e2f4',
      },
      renewed: {
        names: ['photos.example.com', 'www.photos.example.com'],
        issuer: 'CN=Example CA, O=Example Trust',
        notBefore: now - 2 * day,
        notAfter: now + 88 * day,
        chainLength: 2,
        fingerprint: '8c1e5b2d9f4a7e0c3b6d1f8a2e5c9b4d7a0f3e6c1b8d5a2f9e4c7b0d3a6f1e8c',
      },
      expired: {
        names: ['photos.example.com'],
        issuer: 'CN=Example CA, O=Example Trust',
        notBefore: now - 200 * day,
        notAfter: now - 110 * day,
        chainLength: 2,
        fingerprint: '1b4e7a0d3c6f9b2e5a8d1c4f7b0e3a6d9c2f5b8e1a4d7c0f3b6e9a2d5c8f1b4e',
      },
    },
    files: {
      '/data': { kind: 'folder' },
      '/data/tls': { kind: 'folder' },
      '/data/tls/fullchain.pem': {
        kind: 'cert',
        cert: 'current',
        readable: true,
        sizeBytes: 3_870,
        modifiedAt: expiring - 90 * day,
      },
      '/data/tls/privkey.pem': {
        kind: 'key',
        cert: 'current',
        readable: true,
        sizeBytes: 241,
        modifiedAt: expiring - 90 * day,
      },
      '/data/tls/old-fullchain.pem': {
        kind: 'cert',
        cert: 'expired',
        readable: true,
        sizeBytes: 3_866,
        modifiedAt: now - 200 * day,
      },
      '/data/tls/old-privkey.pem': {
        kind: 'key',
        cert: 'expired',
        readable: true,
        sizeBytes: 241,
        modifiedAt: now - 200 * day,
      },
      '/data/icloud-vault.db': {
        kind: 'other',
        readable: true,
        sizeBytes: 12_400_000,
        modifiedAt: now - 60_000,
      },
      '/certs': { kind: 'folder' },
      '/certs/photos.example.com': { kind: 'folder' },
      '/certs/photos.example.com/fullchain.pem': {
        kind: 'cert',
        cert: 'renewed',
        readable: true,
        sizeBytes: 3_874,
        modifiedAt: now - 2 * day,
      },
      '/certs/photos.example.com/privkey.pem': {
        kind: 'key',
        cert: 'renewed',
        readable: true,
        sizeBytes: 241,
        modifiedAt: now - 2 * day,
      },
      '/certs/photos.example.com/cert.pem': {
        kind: 'cert',
        cert: 'renewed',
        readable: true,
        sizeBytes: 1_935,
        modifiedAt: now - 2 * day,
      },
    },
    fileRoots: ['/data', '/certs'],
    mounts: [
      {
        path: '/icloud',
        totalBytes: 3_600_000_000_000,
        freeBytes: 2_540_000_000_000,
        writable: true,
      },
      { path: '/icloud-2', totalBytes: 122_100_000_000, freeBytes: 2_100_000_000, writable: true },
      {
        path: '/backup',
        totalBytes: 8_000_000_000_000,
        freeBytes: 7_120_000_000_000,
        writable: true,
      },
      {
        path: '/media',
        totalBytes: 2_000_000_000_000,
        freeBytes: 900_000_000_000,
        writable: false,
      },
      {
        path: '/icloud-link',
        totalBytes: 8_000_000_000_000,
        freeBytes: 7_120_000_000_000,
        writable: true,
        link: true,
      },
    ],
    channels: [
      {
        id: 'ch_ntfy',
        kind: 'ntfy',
        name: 'ntfy',
        enabled: true,
        settings: { serverUrl: 'https://ntfy.sh', topic: 'wang-family-vault', token: null },
        lastDelivery: { at: now - 2 * day, ok: true },
        deliveries: [
          {
            id: 'dl_3',
            notificationId: 'n_40',
            userId: 'u_ming',
            test: false,
            status: 'sent',
            error: null,
            at: now - 2 * day,
          },
          {
            id: 'dl_2',
            notificationId: 'n_38',
            userId: 'u_meiling',
            test: false,
            status: 'failed',
            error: 'ntfy answered 429 Too Many Requests',
            at: now - 2 * day - 3 * 60 * 60 * 1000,
          },
          {
            id: 'dl_1',
            notificationId: null,
            userId: null,
            test: true,
            status: 'sent',
            error: null,
            at: now - 9 * day,
          },
        ],
      },
    ],
    parked: {},
    channelTestFails: false,
  }
}

/** This area's state, created on first use. */
export function systemState(db: MockDb): SystemState {
  const existing = db.areas.system as SystemState | undefined
  if (existing) return existing
  const created = seed(Date.now())
  db.areas.system = created
  return created
}

/** The update-check settings (read by the updates area). */
export function updateCheckSettings(db: MockDb): SystemState['updateCheck'] {
  return systemState(db).updateCheck
}

function instanceSettings(db: MockDb): InstanceSettings {
  const s = systemState(db)
  return {
    name: s.instance.name,
    defaultLanguage: s.instance.defaultLanguage,
    usersMayLinkAccounts: db.settings.usersMayLinkAccounts,
    requireTotp: db.settings.requireTotp,
    updateCheck: { ...s.updateCheck },
  }
}

// ---------------------------------------------------------------------------
// Network: as crates/icv-server/src/net.

/** A field problem: the code, the English message and its arguments. */
export interface FieldIssue {
  field: string
  code: string
  message: string
  args: MessageArgs
  /** The technical reason, for `detail`. */
  detail: string
}

function issue(
  field: string,
  code: string,
  message: string,
  args: MessageArgs = {},
  detail = `${field}: ${code}`,
): FieldIssue {
  return { field, code, message, args, detail }
}

/** The stored settings with the environment's overrides (`NetworkOverrides::apply`). */
export function withOverrides(
  stored: NetworkSettings,
  overrides: Partial<NetworkSettings>,
): NetworkSettings {
  const s = { ...stored, ...overrides }
  if (overrides.httpsEnabled === false) s.redirectHttpToHttps = false
  return s
}

const ipv4 = /^(\d{1,3})(\.\d{1,3}){3}(\/\d{1,2})?$/

/** `NetworkManager::validate`: settings that cannot work, before anything is opened. */
export function validateNetwork(s: NetworkSettings): FieldIssue | null {
  const portOk = (p: number) => Number.isInteger(p) && p > 0 && p <= 65_535
  if (!portOk(s.httpPort)) return issue('httpPort', 'network.port_invalid', serverText.portInvalid)
  if (s.httpsEnabled) {
    if (!portOk(s.httpsPort))
      return issue('httpsPort', 'network.port_invalid', serverText.portInvalid)
    if (s.httpsPort === s.httpPort)
      return issue('httpsPort', 'network.ports_equal', serverText.portsEqual)
    for (const field of ['certificatePath', 'privateKeyPath'] as const) {
      const path = s[field]
      if (path === null || path === '')
        return issue(field, 'network.path_required', serverText.pathRequired)
      if (!path.startsWith('/'))
        return issue(field, 'tls.path_not_absolute', serverText.pathNotAbsolute)
    }
  } else if (s.redirectHttpToHttps) {
    return issue(
      'redirectHttpToHttps',
      'network.redirect_needs_https',
      serverText.redirectNeedsHttps,
    )
  }
  for (const value of s.trustedProxies) {
    if (!ipv4.test(value) && !value.includes(':')) {
      return issue('trustedProxies', 'network.proxy_invalid', serverText.proxyInvalid, { value })
    }
  }
  return null
}

function iso(ms: number): string {
  return new Date(ms).toISOString()
}

function describe(cert: MockCertificate, now: number): CertificateInfo {
  return {
    names: cert.names,
    subject: `CN=${cert.names[0] ?? ''}`,
    issuer: cert.issuer,
    selfSigned: false,
    notBefore: iso(cert.notBefore),
    notAfter: iso(cert.notAfter),
    daysLeft: Math.floor((cert.notAfter - now) / day),
    fingerprintSha256: cert.fingerprint,
    chainLength: cert.chainLength,
    keyMatches: true,
  }
}

/** `tls::load`: reads a certificate and its key in the server's order. */
export function loadCertificate(
  state: SystemState,
  certPath: string,
  keyPath: string,
  now: number,
): { ok: CertificateInfo; id: string } | { error: FieldIssue } {
  const read = (path: string, field: 'certificatePath' | 'privateKeyPath') => {
    const code = field === 'certificatePath' ? 'tls.certificate_unreadable' : 'tls.key_unreadable'
    // As the server: a relative path is reported on the certificate field.
    if (!path.startsWith('/'))
      return issue('certificatePath', 'tls.path_not_absolute', serverText.pathNotAbsolute)
    const file = state.files[path]
    if (!file)
      return issue(
        field,
        code,
        serverText.fileMissing,
        { path },
        `cannot read ${path}: no such file`,
      )
    if (file.kind === 'folder') return issue(field, code, serverText.notAFile, { path })
    if (!file.readable)
      return issue(field, code, serverText.fileNotPermitted, { path }, `${path}: permission denied`)
    return file
  }
  const certFile = read(certPath, 'certificatePath')
  if ('field' in certFile) return { error: certFile }
  const keyFile = read(keyPath, 'privateKeyPath')
  if ('field' in keyFile) return { error: keyFile }
  if (certFile.kind !== 'cert') {
    return {
      error: issue('certificatePath', 'tls.certificate_missing', serverText.certificateMissing, {
        path: certPath,
      }),
    }
  }
  if (keyFile.kind !== 'key') {
    return {
      error: issue('privateKeyPath', 'tls.key_missing', serverText.keyMissing, { path: keyPath }),
    }
  }
  const cert = state.certificates[certFile.cert]
  if (!cert) {
    return {
      error: issue('certificatePath', 'tls.certificate_missing', serverText.certificateMissing, {
        path: certPath,
      }),
    }
  }
  // As the server reads the certificate: its version, its key, its dates.
  if ((cert.version ?? 3) !== 3) {
    return {
      error: issue('certificatePath', 'tls.certificate_version', serverText.certificateVersion, {
        version: cert.version ?? 1,
      }),
    }
  }
  if (cert.explicitCurve) {
    return {
      error: issue(
        'certificatePath',
        'tls.certificate_explicit_curve',
        serverText.certificateExplicitCurve,
      ),
    }
  }
  if (cert.notBefore > now) {
    return {
      error: issue(
        'certificatePath',
        'tls.certificate_not_yet_valid',
        serverText.certificateNotYetValid,
        { date: iso(cert.notBefore) },
      ),
    }
  }
  if (keyFile.cert !== certFile.cert) {
    // As the server: a key that does not belong is reported on the key.
    return {
      error: issue(
        'privateKeyPath',
        'tls.key_mismatch',
        serverText.keyMismatch,
        {},
        'the private key does not belong to the certificate',
      ),
    }
  }
  if (cert.notAfter <= now) {
    return {
      error: issue('certificatePath', 'tls.certificate_expired', serverText.certificateExpired, {
        date: iso(cert.notAfter),
      }),
    }
  }
  return { ok: describe(cert, now), id: certFile.cert }
}

function effectiveBody(state: SystemState, now: number, db?: MockDb): EffectiveNetwork {
  const s = state.network.running
  const loaded = s.httpsEnabled && state.network.runningCert
  const cert = loaded ? state.certificates[state.network.runningCert ?? ''] : undefined
  const certificate = cert ? describe(cert, now) : null
  // With the package, the ports people use are the NAS side of its mapping.
  const people = db ? packagePublicPorts(db) : null
  return {
    http: { port: s.httpPort, address: '0.0.0.0', publicPort: people?.http ?? s.httpPort },
    https: s.httpsEnabled
      ? { port: s.httpsPort, address: '0.0.0.0', publicPort: people?.https ?? s.httpsPort }
      : null,
    certificate,
    redirectHttpToHttps: s.httpsEnabled && s.redirectHttpToHttps,
    trustedProxies: s.trustedProxies,
  }
}

const overridable: (keyof NetworkSettings)[] = [
  'httpPort',
  'httpsEnabled',
  'httpsPort',
  'certificatePath',
  'privateKeyPath',
  'redirectHttpToHttps',
  'trustedProxies',
]

/** The addresses that reach the service now, from the host of the request (`view` in network.rs). */
export function urlsFor(effective: EffectiveNetwork, host: string): string[] {
  const urls: string[] = []
  if (effective.https) {
    const port = effective.https.publicPort
    urls.push(port === 443 ? `https://${host}/` : `https://${host}:${port}/`)
  }
  if (effective.http && !effective.redirectHttpToHttps) {
    const port = effective.http.publicPort
    urls.push(port === 80 ? `http://${host}/` : `http://${host}:${port}/`)
  }
  return urls
}

const certificateWarningDays = 30

function networkView(state: SystemState, request: Request, now: number, db?: MockDb): NetworkView {
  const effective = effectiveBody(state, now, db)
  return {
    settings: { ...state.network.stored },
    effective,
    overriddenByEnvironment: overridable.filter((f) => state.network.overrides[f] !== undefined),
    problems: state.network.problems,
    certificateCheckSeconds: 5,
    certificateWarningDays,
    urls: urlsFor(effective, new URL(request.url).hostname),
    installedByPackage: state.package !== undefined,
  }
}

/** Keeps the navigation's warning in step with the network (`get_attention` in the server). */
export function syncSystemWarnings(db: MockDb, now = Date.now()): void {
  const state = systemState(db)
  const cert = effectiveBody(state, now).certificate
  db.systemWarnings =
    state.network.problems.length + (cert && cert.daysLeft <= certificateWarningDays ? 1 : 0)
}

/** `apply_locked`: validate, load the certificate, open the ports; nothing changes on error. */
export function applyNetwork(
  state: SystemState,
  stored: NetworkSettings,
  now: number,
): FieldIssue | null {
  const eff = withOverrides(stored, state.network.overrides)
  const invalid = validateNetwork(eff)
  if (invalid) return invalid
  let certId: string | null = null
  if (eff.httpsEnabled) {
    const loaded = loadCertificate(state, eff.certificatePath ?? '', eff.privateKeyPath ?? '', now)
    if ('error' in loaded) return loaded.error
    certId = loaded.id
  }
  const running = state.network.running
  const bind = (which: 'http' | 'https', port: number): FieldIssue | null =>
    state.network.portsInUse.includes(port)
      ? issue(
          which === 'http' ? 'httpPort' : 'httpsPort',
          'network.port_in_use',
          serverText.portInUse,
          { port },
          `cannot listen on port ${port} (${which}): Address in use (os error 98)`,
        )
      : null
  if (eff.httpPort !== running.httpPort) {
    const failed = bind('http', eff.httpPort)
    if (failed) return failed
  }
  if (eff.httpsEnabled && !(running.httpsEnabled && eff.httpsPort === running.httpsPort)) {
    const failed = bind('https', eff.httpsPort)
    if (failed) return failed
  }
  state.network.stored = { ...stored }
  state.network.running = eff
  state.network.runningCert = certId
  state.network.problems = state.network.problems.filter(
    (p) =>
      !['network.change_failed', 'network.startup_failed', 'tls.reload_failed'].includes(p.code),
  )
  return null
}

/** A problem with one field and the technical `detail`, as the server writes it. */
function fieldProblem(status: number, code: string, message: string, found: FieldIssue): Response {
  const body: Problem = {
    type: 'about:blank',
    title: message,
    status,
    code,
    message,
    args: {},
    fields: { [found.field]: { code: found.code, message: found.message, args: found.args } },
    detail: found.detail,
  }
  return HttpResponse.json(body, {
    status,
    headers: { 'Content-Type': 'application/problem+json' },
  })
}

const networkFields = new Set<string>(overridable)

function readNetworkSettings(body: unknown): NetworkSettings | null {
  if (typeof body !== 'object' || body === null) return null
  const b = body as Record<string, unknown>
  if (Object.keys(b).some((k) => !networkFields.has(k))) return null
  const defaults: NetworkSettings = {
    httpPort: 8484,
    httpsEnabled: false,
    httpsPort: 8485,
    certificatePath: null,
    privateKeyPath: null,
    redirectHttpToHttps: false,
    trustedProxies: [],
  }
  const s = { ...defaults, ...(b as Partial<NetworkSettings>) }
  const port = (v: unknown) => typeof v === 'number' && Number.isInteger(v) && v >= 0 && v <= 65_535
  const path = (v: unknown) => v === null || typeof v === 'string'
  if (!port(s.httpPort) || !port(s.httpsPort)) return null
  if (typeof s.httpsEnabled !== 'boolean' || typeof s.redirectHttpToHttps !== 'boolean') return null
  if (!path(s.certificatePath) || !path(s.privateKeyPath)) return null
  if (!Array.isArray(s.trustedProxies) || s.trustedProxies.some((p) => typeof p !== 'string'))
    return null
  return s
}

// ---------------------------------------------------------------------------
// The certificate file chooser.

function inside(path: string, root: string): boolean {
  return path === root || path.startsWith(`${root}/`)
}

function listFiles(state: SystemState, path: string | null): FileListing | 'outside' | 'missing' {
  const entry = (p: string): FileEntry => {
    const file = state.files[p]
    const name = p.slice(p.lastIndexOf('/') + 1)
    if (!file || file.kind === 'folder') {
      return { name, path: p, kind: 'folder', sizeBytes: null, modifiedAt: null }
    }
    return {
      name,
      path: p,
      kind: 'file',
      sizeBytes: file.sizeBytes,
      modifiedAt: iso(file.modifiedAt),
    }
  }
  if (path === null || path === '') {
    return { path: null, parent: null, roots: state.fileRoots, entries: state.fileRoots.map(entry) }
  }
  const clean = path.length > 1 ? path.replace(/\/+$/, '') : path
  const root = state.fileRoots.find((r) => inside(clean, r))
  if (!root || clean.split('/').includes('..')) return 'outside'
  if (state.files[clean]?.kind !== 'folder') return 'missing'
  const children = Object.keys(state.files)
    .filter((p) => p.startsWith(`${clean}/`) && !p.slice(clean.length + 1).includes('/'))
    .map(entry)
    .sort((a, b) =>
      a.kind === b.kind ? a.name.localeCompare(b.name) : a.kind === 'folder' ? -1 : 1,
    )
  const parent = clean === root ? null : clean.slice(0, clean.lastIndexOf('/'))
  return { path: clean, parent, roots: state.fileRoots, entries: children }
}

// ---------------------------------------------------------------------------
// Backup roots: db.roots, as the accounts area reads them.

function rootBody(db: MockDb, root: MockDb['roots'][number]): BackupRoot {
  return {
    path: root.path,
    totalBytes: root.totalBytes,
    freeBytes: root.freeBytes,
    accounts: db.accounts
      .filter((a) => a.detail.backupPath.startsWith(`${root.path}/`))
      .map((a) => ({ id: a.id, name: a.name, backupFolder: a.detail.backupPath })),
  }
}

const systemFolders = [
  '/',
  '/bin',
  '/boot',
  '/cache',
  '/data',
  '/dev',
  '/etc',
  '/lib',
  '/proc',
  '/root',
  '/run',
  '/sbin',
  '/sys',
  '/tmp',
  '/usr',
  '/var',
]

function overlaps(a: string, b: string): boolean {
  return inside(a, b) || inside(b, a)
}

// ---------------------------------------------------------------------------
// Notification channels.

function channelSettingsBody(channel: MockChannel): ChannelSettings {
  const s = channel.settings
  const text = (key: string) => (typeof s[key] === 'string' ? s[key] : '')
  switch (channel.kind) {
    case 'ntfy':
      return {
        kind: 'ntfy',
        serverUrl: text('serverUrl'),
        topic: text('topic'),
        tokenSet: !!s.token,
      }
    case 'email':
      return {
        kind: 'email',
        host: text('host'),
        port: typeof s.port === 'number' ? s.port : 587,
        security: (text('security') || 'starttls') as 'starttls' | 'tls' | 'none',
        username: typeof s.username === 'string' ? s.username : null,
        passwordSet: !!s.password,
        from: text('from'),
      }
    case 'telegram':
      return { kind: 'telegram', chatId: text('chatId'), botTokenSet: !!s.botToken }
    case 'discord':
      return { kind: 'discord', webhookUrlSet: !!s.webhookUrl }
    case 'webhook':
      return { kind: 'webhook', url: text('url'), secretSet: !!s.secret }
  }
}

function channelBody(db: MockDb, channel: MockChannel): ChannelConfig {
  return {
    id: channel.id,
    kind: channel.kind,
    name: channel.name,
    enabled: channel.enabled,
    settings: channelSettingsBody(channel),
    recipients: db.users.filter((u) =>
      u.channels.some((c) => c.id === channel.id && c.enabled && channel.enabled),
    ).length,
    lastDelivery: channel.lastDelivery
      ? {
          at: iso(channel.lastDelivery.at),
          ok: channel.lastDelivery.ok,
          error: channel.lastDelivery.ok
            ? null
            : { code: 'channel.send_failed', message: systemMessages.channelSendFailed, args: {} },
        }
      : null,
  }
}

const isUrl = (v: unknown) => typeof v === 'string' && /^https?:\/\/[^\s/]+/.test(v)

/** What is wrong with a channel's input, by field (`settings.<name>` for its settings). */
/** As the server (its SMTP check): a local part, an `@`, a domain with a dot. */
export function validEmail(address: string): boolean {
  return /^[^@\s<>()[\]\\,;:"]{1,64}@[\p{L}\p{N}-]+(\.[\p{L}\p{N}-]+)+$/u.test(address)
}

/** A Telegram chat: a number (groups are negative) or `@channelname`. */
export function validChat(chat: string): boolean {
  return /^-?\d{1,20}$/.test(chat) || /^@[A-Za-z0-9_]{5,32}$/.test(chat)
}

/** A Telegram bot token: `<digits>:<letters, digits, - and _>`. */
function validBotToken(token: string): boolean {
  return /^\d{1,20}:[A-Za-z0-9_-]{20,100}$/.test(token)
}

function channelIssues(
  input: Partial<ChannelInput>,
  kind: ChannelKind,
  existing: MockChannel | null,
): Record<string, { code: string; message: string }> {
  const out: Record<string, { code: string; message: string }> = {}
  const required = (field: string) => {
    out[field] = { code: 'channel.required', message: systemMessages.channelRequired }
  }
  if (input.name?.trim() === '') {
    out.name = { code: 'channel.name_required', message: systemMessages.channelNameRequired }
  }
  const s = input.settings as Record<string, unknown> | undefined
  if (!s) return out
  const has = (key: string) => typeof s[key] === 'string' && s[key].trim() !== ''
  const secretKept = (key: string) => !(key in s) && !!existing?.settings[key]
  // As the server: a field left out keeps the stored value.
  const value = (key: string) =>
    typeof s[key] === 'string' ? s[key].trim() : (existing?.settings[key] ?? '')
  switch (kind) {
    case 'ntfy': {
      const server = String(value('serverUrl'))
      if (!server) required('settings.serverUrl')
      else if (!isUrl(server))
        out['settings.serverUrl'] = {
          code: 'channel.url_invalid',
          message: systemMessages.channelUrlInvalid,
        }
      const topic = String(value('topic'))
      if (!topic) required('settings.topic')
      else if (!/^[A-Za-z0-9_-]{1,64}$/.test(topic))
        out['settings.topic'] = {
          code: 'channel.topic_invalid',
          message: systemMessages.channelTopicInvalid,
        }
      const token = s.token
      const control =
        typeof token === 'string' &&
        Array.from({ length: token.length }, (_, i) => token.charCodeAt(i)).some((c) => c < 32)
      if (typeof token === 'string' && (token.length > 512 || control))
        out['settings.token'] = { code: 'value.invalid', message: systemMessages.valueInvalid }
      break
    }
    case 'email':
      if (!has('host')) required('settings.host')
      if (typeof s.port !== 'number' || s.port < 1 || s.port > 65_535)
        out['settings.port'] = { code: 'network.port_invalid', message: serverText.portInvalid }
      if (!has('from')) required('settings.from')
      else if (!validEmail(String(value('from'))))
        out['settings.from'] = {
          code: 'channel.email_invalid',
          message: systemMessages.channelEmailInvalid,
        }
      break
    case 'telegram':
      if (!has('chatId')) required('settings.chatId')
      else if (!validChat(String(value('chatId'))))
        out['settings.chatId'] = {
          code: 'channel.chat_invalid',
          message: systemMessages.channelChatInvalid,
        }
      if (!has('botToken') && !secretKept('botToken')) required('settings.botToken')
      else if (has('botToken') && !validBotToken(String(value('botToken'))))
        out['settings.botToken'] = { code: 'value.invalid', message: systemMessages.valueInvalid }
      break
    case 'discord':
      if (!secretKept('webhookUrl') && !isUrl(s.webhookUrl))
        out['settings.webhookUrl'] = {
          code: 'channel.url_invalid',
          message: systemMessages.channelUrlInvalid,
        }
      break
    case 'webhook':
      if (!isUrl(s.url))
        out['settings.url'] = {
          code: 'channel.url_invalid',
          message: systemMessages.channelUrlInvalid,
        }
      break
  }
  return out
}

function storeSettings(channel: MockChannel, input: ChannelSettingsInput): MockChannel['settings'] {
  const next: MockChannel['settings'] = { ...channel.settings }
  for (const [key, value] of Object.entries(input)) {
    if (key === 'kind') continue
    next[key] = value
  }
  return next
}

/** Me lists the channels administrators switched on; a user's choice waits while one is off. */
function syncUserChannels(db: MockDb, state: SystemState) {
  for (const user of db.users) {
    const parked = (state.parked[user.id] ??= [])
    const current = [...user.channels, ...parked]
    user.channels = []
    state.parked[user.id] = []
    for (const channel of state.channels) {
      const known = current.find((c) => c.id === channel.id)
      const shared =
        channel.kind === 'ntfy' ? 'topic' : channel.kind === 'telegram' ? 'chatId' : null
      const sharedValue = shared ? channel.settings[shared] : null
      const entry = {
        id: channel.id,
        kind: channel.kind,
        name: channel.name,
        // An address of one's own stays; email has no shared one.
        address: known?.address ?? null,
        defaultAddress: typeof sharedValue === 'string' && sharedValue ? sharedValue : null,
        takesAddress:
          channel.kind === 'ntfy' || channel.kind === 'email' || channel.kind === 'telegram',
        // Off until the person turns it on, also for administrators (2026-11-27).
        enabled: known?.enabled ?? false,
      }
      if (channel.enabled) user.channels.push(entry)
      else state.parked[user.id]?.push(entry)
    }
  }
}

// ---------------------------------------------------------------------------

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route, store } = kit

  function kindUnsupported() {
    return kit.validation({
      'settings.kind': {
        code: 'channel.kind_unsupported',
        message: systemMessages.channelKindUnsupported,
      },
    })
  }

  /** Administrators only, as the server's `Admin` extractor. */
  function admin(): { db: MockDb; user: MockUser } | Response {
    const db = store.get()
    const user = kit.signedIn(db)
    if (!user) return kit.problem(401, 'auth.unauthenticated')
    if (!kit.isAdmin(user)) return kit.problem(403, 'auth.forbidden')
    return { db, user }
  }

  function settingsAudit(db: MockDb, user: MockUser, setting: string) {
    kit.audit(db, {
      actor: user,
      action: 'settings.update',
      message: serverText.auditSettings,
      args: { actor: user.displayName, setting },
      detail: { key: setting },
    })
  }

  return [
    http.get(
      `${base}/settings`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        return HttpResponse.json(instanceSettings(found.db))
      }),
    ),

    http.patch(
      `${base}/settings`,
      route(async ({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user } = found
        const state = systemState(db)
        const body = await kit.readJson<
          Omit<InstanceSettingsUpdate, 'updateCheck'> & {
            updateCheck?: Partial<NonNullable<InstanceSettingsUpdate['updateCheck']>>
          }
        >(request)
        if (typeof body.name === 'string') {
          const len = Array.from(body.name.trim()).length
          // eslint-disable-next-line no-control-regex
          if (len === 0 || len > 100 || /[\u0000-\u001f]/.test(body.name)) {
            return kit.validation({
              name: { code: 'name.invalid', message: serverText.nameInvalid },
            })
          }
        }
        if (
          typeof body.defaultLanguage === 'string' &&
          !/^[A-Za-z][A-Za-z0-9-]{1,34}$/.test(body.defaultLanguage)
        ) {
          return kit.validation({
            defaultLanguage: { code: 'language.invalid', message: serverText.languageInvalid },
          })
        }
        if (body.name !== undefined || body.defaultLanguage !== undefined) {
          if (typeof body.name === 'string') state.instance.name = body.name.trim()
          if (body.defaultLanguage !== undefined)
            state.instance.defaultLanguage = body.defaultLanguage
          settingsAudit(db, user, 'instance')
        }
        if (typeof body.usersMayLinkAccounts === 'boolean') {
          db.settings.usersMayLinkAccounts = body.usersMayLinkAccounts
          settingsAudit(db, user, 'users_may_link_accounts')
        }
        if (typeof body.requireTotp === 'boolean') {
          db.settings.requireTotp = body.requireTotp
          settingsAudit(db, user, 'security')
        }
        if (body.updateCheck) {
          // As the server: the whole object, missing fields at their defaults.
          state.updateCheck = {
            automatic: body.updateCheck.automatic ?? true,
            includePrereleases: body.updateCheck.includePrereleases ?? false,
          }
          settingsAudit(db, user, 'updates')
        }
        return HttpResponse.json(instanceSettings(db))
      }),
    ),

    http.get(
      `${base}/settings/security`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        const { db } = found
        return HttpResponse.json<SecuritySummary>({
          userCount: db.users.length,
          withoutTotp: db.users.filter((u) => !u.totpEnabled).map(kit.summary),
        })
      }),
    ),

    http.get(
      `${base}/settings/network`,
      route(({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        settlePorts(found.db, kit)
        syncSystemWarnings(found.db)
        return HttpResponse.json(networkView(systemState(found.db), request, Date.now(), found.db))
      }),
    ),

    http.put(
      `${base}/settings/network`,
      route(async ({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user } = found
        const state = systemState(db)
        let raw: unknown
        try {
          raw = await request.json()
        } catch {
          return kit.problem(400, 'request.invalid_json', {
            message: 'The request could not be read.',
          })
        }
        const settings = readNetworkSettings(raw)
        if (!settings) return kit.problem(422, 'validation.failed')
        const failed = applyNetwork(state, settings, Date.now())
        if (failed) {
          kit.audit(db, {
            actor: user,
            action: 'network.apply_failed',
            message: serverText.auditNetworkApplyFailed,
            args: { actor: user.displayName },
            detail: { reason: failed.code },
          })
          return fieldProblem(409, 'network.apply_failed', serverText.networkApplyFailed, failed)
        }
        const view = networkView(state, request, Date.now(), db)
        kit.audit(db, {
          actor: user,
          action: 'network.apply',
          message: serverText.auditNetworkApply,
          args: { actor: user.displayName },
          detail: {
            http_port: view.effective.http?.port ?? null,
            https_port: view.effective.https?.port ?? null,
            redirect: view.effective.redirectHttpToHttps,
          },
        })
        syncSystemWarnings(db)
        return HttpResponse.json(view)
      }),
    ),

    http.post(
      `${base}/settings/network/validate`,
      route(async ({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        const body = await kit.readJson<{ certificatePath: string; privateKeyPath: string }>(
          request,
        )
        if (typeof body.certificatePath !== 'string' || typeof body.privateKeyPath !== 'string') {
          return kit.problem(422, 'validation.failed')
        }
        const loaded = loadCertificate(
          systemState(found.db),
          body.certificatePath,
          body.privateKeyPath,
          Date.now(),
        )
        if ('error' in loaded) {
          return fieldProblem(
            422,
            'tls.certificate_invalid',
            serverText.certificateInvalid,
            loaded.error,
          )
        }
        return HttpResponse.json(loaded.ok)
      }),
    ),

    http.get(
      `${base}/settings/network/files`,
      route(({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        // The server has no file chooser yet: it answers 404 for this path.
        if (systemState(found.db).noFileChooser) return kit.problem(404, 'not_found')
        const path = new URL(request.url).searchParams.get('path')
        const listing = listFiles(systemState(found.db), path)
        if (listing === 'outside') {
          return kit.problem(403, 'files.outside_allowed', { message: systemMessages.filesOutside })
        }
        if (listing === 'missing') return kit.problem(404, 'not_found')
        return HttpResponse.json(listing)
      }),
    ),

    http.get(
      `${base}/settings/roots`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        const { db } = found
        return HttpResponse.json({ items: db.roots.map((r) => rootBody(db, r)) })
      }),
    ),

    http.post(
      `${base}/settings/roots`,
      route(async ({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user } = found
        const state = systemState(db)
        const body = await kit.readJson<{ path: string }>(request)
        const raw = typeof body.path === 'string' ? body.path.trim() : ''
        const path = raw.length > 1 ? raw.replace(/\/+$/, '') : raw
        const field = (code: string, message: string, args: MessageArgs = {}) =>
          kit.validation({ path: { code, message, args } })
        if (!path.startsWith('/')) return field('root.not_absolute', serverText.pathNotAbsolute)
        if (path.split('/').some((part) => part === '.' || part === '..')) {
          return field('root.not_absolute', systemMessages.rootPathInvalid)
        }
        if (systemFolders.some((f) => path === f || (f !== '/' && inside(path, f)))) {
          return field('root.system', systemMessages.rootSystem, { path })
        }
        const other = db.roots.find((r) => overlaps(path, r.path))
        if (other)
          return field('root.overlaps', systemMessages.rootOverlaps, { path, other: other.path })
        const mount = state.mounts.find((m) => inside(path, m.path))
        // As the server: a link is not a folder of its own.
        if (!mount || mount.link) return field('root.missing', systemMessages.rootMissing, { path })
        if (!mount.writable)
          return field('root.not_writable', systemMessages.rootNotWritable, { path })
        const root = { path, totalBytes: mount.totalBytes, freeBytes: mount.freeBytes }
        db.roots.push(root)
        kit.audit(db, {
          actor: user,
          action: 'roots.add',
          message: systemMessages.auditRootAdd,
          args: { actor: user.displayName, path },
          detail: { path },
        })
        return HttpResponse.json(rootBody(db, root), { status: 201 })
      }),
    ),

    http.delete(
      `${base}/settings/roots`,
      route(({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user } = found
        const path = new URL(request.url).searchParams.get('path') ?? ''
        const root = db.roots.find((r) => r.path === path)
        if (!root) return kit.problem(404, 'not_found')
        const using = rootBody(db, root).accounts
        if (using.length > 0) {
          return kit.problem(409, 'root.in_use', {
            message: using.length === 1 ? systemMessages.rootInUseOne : systemMessages.rootInUse,
            args: { count: using.length, path },
          })
        }
        if (db.roots.length === 1) {
          return kit.problem(409, 'root.last', { message: systemMessages.rootLast })
        }
        db.roots = db.roots.filter((r) => r !== root)
        kit.audit(db, {
          actor: user,
          action: 'roots.remove',
          message: systemMessages.auditRootRemove,
          args: { actor: user.displayName, path },
          detail: { path },
        })
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    http.get(
      `${base}/settings/notification-channels`,
      route(() => {
        const found = admin()
        if (found instanceof Response) return found
        const { db } = found
        return HttpResponse.json({
          items: systemState(db).channels.map((c) => channelBody(db, c)),
        })
      }),
    ),

    http.post(
      `${base}/settings/notification-channels`,
      route(async ({ request }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user } = found
        const state = systemState(db)
        const body = await kit.readJson<ChannelInput>(request)
        const settings = body.settings
        if (!settings || typeof body.name !== 'string') {
          return kit.problem(422, 'validation.failed')
        }
        const kind = settings.kind
        if (!['ntfy', 'email', 'telegram', 'discord', 'webhook'].includes(kind)) {
          return kindUnsupported()
        }
        const problems = channelIssues(body, kind, null)
        if (Object.keys(problems).length > 0) return kit.validation(problems)
        db.nextId += 1
        const channel: MockChannel = {
          id: `ch_${db.nextId}`,
          kind,
          name: body.name.trim(),
          enabled: body.enabled ?? true,
          settings: {},
          lastDelivery: null,
        }
        channel.settings = storeSettings(channel, settings)
        state.channels.push(channel)
        syncUserChannels(db, state)
        kit.audit(db, {
          actor: user,
          action: 'channel.create',
          message: systemMessages.auditChannelAdd,
          args: { actor: user.displayName, name: channel.name },
          detail: { kind },
        })
        return HttpResponse.json(channelBody(db, channel), { status: 201 })
      }),
    ),

    http.patch(
      `${base}/settings/notification-channels/:id`,
      route(async ({ request, params }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user } = found
        const state = systemState(db)
        const channel = state.channels.find((c) => c.id === params.id)
        if (!channel) return kit.problem(404, 'not_found')
        const body = await kit.readJson<ChannelInput>(request)
        if (body.settings && body.settings.kind !== channel.kind) return kindUnsupported()
        const problems = channelIssues(body, channel.kind, channel)
        if (Object.keys(problems).length > 0) return kit.validation(problems)
        if (typeof body.name === 'string') channel.name = body.name.trim()
        if (typeof body.enabled === 'boolean') channel.enabled = body.enabled
        if (body.settings) channel.settings = storeSettings(channel, body.settings)
        syncUserChannels(db, state)
        kit.audit(db, {
          actor: user,
          action: 'channel.update',
          message: systemMessages.auditChannelChange,
          args: { actor: user.displayName, name: channel.name },
          detail: { kind: channel.kind },
        })
        return HttpResponse.json(channelBody(db, channel))
      }),
    ),

    http.delete(
      `${base}/settings/notification-channels/:id`,
      route(({ params }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db, user } = found
        const state = systemState(db)
        const channel = state.channels.find((c) => c.id === params.id)
        if (!channel) return kit.problem(404, 'not_found')
        state.channels = state.channels.filter((c) => c !== channel)
        syncUserChannels(db, state)
        kit.audit(db, {
          actor: user,
          action: 'channel.delete',
          message: systemMessages.auditChannelRemove,
          args: { actor: user.displayName, name: channel.name },
          detail: { kind: channel.kind },
        })
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    // Server addition: the channel's latest deliveries, newest first.
    http.get(
      `${base}/settings/notification-channels/:id/deliveries`,
      route(({ params }) => {
        const found = admin()
        if (found instanceof Response) return found
        const channel = systemState(found.db).channels.find((c) => c.id === params.id)
        if (!channel) return kit.problem(404, 'not_found')
        return HttpResponse.json<ChannelDeliveryList>({
          items: (channel.deliveries ?? []).slice(0, 100).map(({ at, ...d }) => ({
            ...d,
            createdAt: new Date(at).toISOString(),
          })),
        })
      }),
    ),

    http.post(
      `${base}/settings/notification-channels/:id/test`,
      route(({ params }) => {
        const found = admin()
        if (found instanceof Response) return found
        const { db } = found
        const state = systemState(db)
        const channel = state.channels.find((c) => c.id === params.id)
        if (!channel) return kit.problem(404, 'not_found')
        const ok = !state.channelTestFails
        channel.lastDelivery = { at: Date.now(), ok }
        channel.deliveries = [
          {
            id: `dl_${String(Date.now())}`,
            notificationId: null,
            userId: null,
            test: true,
            status: ok ? 'sent' : 'failed',
            error: ok ? null : 'connection refused (ntfy.sh:443)',
            at: Date.now(),
          },
          ...(channel.deliveries ?? []),
        ]
        return HttpResponse.json({
          ok,
          error: ok
            ? null
            : { code: 'channel.test_failed', message: systemMessages.channelTestFailed, args: {} },
        })
      }),
    ),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** Something else on the host listens on 9443 (applying it fails). */
  'port-9443-in-use': (db) => {
    systemState(db).network.portsInUse.push(9443)
  },
  /** The service may not read the private key in use. */
  'private-key-unreadable': (db) => {
    const file = systemState(db).files['/data/tls/privkey.pem']
    if (file?.kind === 'key') file.readable = false
  },
  /** `/data/tls/privkey.pem` holds the key of another certificate. */
  'private-key-mismatch': (db) => {
    const file = systemState(db).files['/data/tls/privkey.pem']
    if (file?.kind === 'key') file.cert = 'expired'
  },
  /**
   * Two pairs browsers refuse, under `/data/tls`: `v1-*.pem` (an X.509
   * version 1 certificate, as LibreSSL's `req -x509` makes) and `ec-*.pem`
   * (an elliptic-curve key with explicit parameters).
   */
  'refused-certificates': (db) => {
    const state = systemState(db)
    const current = state.certificates.current
    if (!current) return
    const now = Date.now()
    state.certificates.v1 = { ...current, version: 1, fingerprint: 'a1'.repeat(32) }
    state.certificates.ec = { ...current, explicitCurve: true, fingerprint: 'e2'.repeat(32) }
    for (const id of ['v1', 'ec']) {
      const file = { readable: true, sizeBytes: 1_200, modifiedAt: now - day }
      state.files[`/data/tls/${id}-cert.pem`] = { kind: 'cert', cert: id, ...file }
      state.files[`/data/tls/${id}-key.pem`] = { kind: 'key', cert: id, ...file }
    }
  },
  /** The certificate in use was renewed: no warning. */
  'certificate-renewed': (db) => {
    const state = systemState(db)
    state.network.stored.certificatePath = '/certs/photos.example.com/fullchain.pem'
    state.network.stored.privateKeyPath = '/certs/photos.example.com/privkey.pem'
    state.network.running = { ...state.network.stored }
    state.network.runningCert = 'renewed'
    db.notifications = db.notifications.filter((n) => n.kind !== 'tls.expiring')
    syncSystemWarnings(db)
  },
  /** HTTP only, the way a fresh install starts. */
  'https-off': (db) => {
    const state = systemState(db)
    state.network.stored = {
      httpPort: 8484,
      httpsEnabled: false,
      httpsPort: 8485,
      certificatePath: null,
      privateKeyPath: null,
      redirectHttpToHttps: false,
      trustedProxies: [],
    }
    state.network.running = { ...state.network.stored }
    state.network.runningCert = null
    db.notifications = db.notifications.filter((n) => n.kind !== 'tls.expiring')
    syncSystemWarnings(db)
  },
  /** `ICV_HTTP_PORT` is set on the container. */
  'network-env-override': (db) => {
    systemState(db).network.overrides = { httpPort: 8080 }
  },
  /** Renewed certificate files could not be loaded; the old certificate stays. */
  'certificate-reload-failed': (db) => {
    systemState(db).network.problems.push({
      code: 'tls.reload_failed',
      message: serverText.tlsReloadFailed,
      args: {},
      at: new Date(Date.now() - 3_600_000).toISOString(),
    })
    syncSystemWarnings(db)
  },
  /** The disk of `/icloud-2` cannot be read: the server reports 0 for both of its sizes. */
  'root-disk-unreadable': (db) => {
    const root = db.roots.find((r) => r.path === '/icloud-2')
    if (root) {
      root.totalBytes = 0
      root.freeBytes = 0
    }
  },
  /** As the server today: no file chooser (`GET /settings/network/files` answers 404). */
  'no-file-chooser': (db) => {
    systemState(db).noFileChooser = true
  },
  /** Sending a test message through any channel fails. */
  'channel-test-fails': (db) => {
    systemState(db).channelTestFails = true
  },
  /** Everyone must set up two-step verification. */
  'require-totp': (db) => {
    db.settings.requireTotp = true
  },
  /** Users may not link their own iCloud accounts. */
  'users-may-not-link': (db) => {
    db.settings.usersMayLinkAccounts = false
  },
}
