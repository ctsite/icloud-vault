import { describe, expect, it } from 'vitest'

import {
  changedPorts,
  moveStep,
  nasFollows,
  outage,
  packageMode,
  packagePorts,
  portsMove,
  recentOutcome,
  wantedPorts,
  withPort,
} from './package-ports'

import type { NetworkView, PackageNetwork, PackagePorts, PortChange, PortSet } from '@/api/types'

function view(urls: string[], installed = true): NetworkView {
  return {
    settings: {
      httpPort: 8484,
      httpsEnabled: true,
      httpsPort: 8485,
      certificatePath: '/certs/fullchain.pem',
      privateKeyPath: '/certs/privkey.pem',
      redirectHttpToHttps: true,
      trustedProxies: [],
    },
    effective: {
      http: { port: 8484, address: '0.0.0.0', publicPort: 8484 },
      https: { port: 8485, address: '0.0.0.0', publicPort: 8485 },
      certificate: null,
      redirectHttpToHttps: true,
      trustedProxies: [],
    },
    overriddenByEnvironment: ['httpPort', 'httpsPort'],
    problems: [],
    certificateCheckSeconds: 5,
    certificateWarningDays: 30,
    urls,
    installedByPackage: installed,
  }
}

const nas: PackagePorts = {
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

const ports = (
  http: number,
  https: number,
  nasHttp: number | null,
  nasHttps: number | null,
): PortSet => ({ httpPort: http, httpsPort: https, nasHttpPort: nasHttp, nasHttpsPort: nasHttps })

function pkg(overrides: Partial<PackageNetwork> = {}): PackageNetwork {
  return {
    reachable: true,
    canChangePorts: true,
    managerVersion: '0.2.0',
    requiredPackage: null,
    network: nas,
    change: null,
    ...overrides,
  }
}

describe('the network page with the QNAP package', () => {
  it('knows whether the ports are changed through the package, locked, or as before', () => {
    const v = view(['https://nas.local:8485/'])
    expect(packageMode(view([], false), pkg())).toEqual({ kind: 'none' })
    expect(packageMode(v, undefined)).toEqual({ kind: 'none' })
    expect(packageMode(v, pkg())).toEqual({ kind: 'editable', network: nas })
    expect(packageMode(v, pkg({ reachable: false, network: null }))).toEqual({
      kind: 'editable',
      network: null,
    })
    expect(
      packageMode(v, pkg({ canChangePorts: false, network: null, requiredPackage: '0.2.0' })),
    ).toEqual({ kind: 'locked', requiredPackage: '0.2.0' })
  })

  it('starts the fields from the package and finds what changed', () => {
    const v = view([])
    expect(packagePorts(v, { ...nas, httpsPort: 9443 })).toEqual({ http: 8484, https: 9443 })
    expect(packagePorts(v, null)).toEqual({ http: 8484, https: 8485 })
    const base = { http: 8484, https: 8485 }
    expect(wantedPorts({ httpPort: '8484', httpsPort: '8485' }, base)).toBeNull()
    expect(wantedPorts({ httpPort: '8484', httpsPort: 'x' }, base)).toBeNull()
    expect(wantedPorts({ httpPort: ' 8484', httpsPort: '9443' }, base)).toEqual({
      http: 8484,
      https: 9443,
    })
    expect(changedPorts({ http: 8484, https: 9443 }, base)).toBe('https')
    expect(changedPorts({ http: 9000, https: 8485 }, base)).toBe('http')
    expect(changedPorts({ http: 9000, https: 9443 }, base)).toBe('both')
  })

  it('says whether the NAS side follows', () => {
    expect(nasFollows(nas, 'httpsPort')).toBe(true)
    expect(nasFollows({ ...nas, nasHttpsPort: 9000 }, 'httpsPort')).toBe(false)
    expect(nasFollows({ ...nas, mode: 'own', nasHttpPort: null }, 'httpPort')).toBe(false)
  })

  it('writes addresses without the default ports', () => {
    expect(withPort('https://photos.example.com:8485/', 443)).toBe('https://photos.example.com/')
    expect(withPort('http://192.0.2.20/', 8484)).toBe('http://192.0.2.20:8484/')
  })

  it('moves the page when the port it came in on changes, and only then', () => {
    const v = view(['https://nas.local:8485/'])
    const from = ports(8484, 8485, 8484, 8485)
    const to = ports(8484, 9443, 8484, 9443)
    // On HTTPS, the HTTPS port changes: the page moves.
    expect(portsMove(v, nas, from, to, { href: 'https://nas.local:8485/settings/x?a=1' })).toEqual({
      before: 'https://nas.local:8485/',
      after: 'https://nas.local:9443/',
      addressChanges: true,
      pageAfter: 'https://nas.local:9443/settings/x?a=1',
    })
    // On HTTP while HTTPS changes: the page stays.
    expect(
      portsMove(v, nas, from, to, { href: 'http://nas.local:8484/settings' }).pageAfter,
    ).toBeNull()
    // Behind a reverse proxy (another port): the page stays.
    expect(
      portsMove(v, nas, from, to, { href: 'https://photos.example.com/settings' }).pageAfter,
    ).toBeNull()
    // Mapped on the QTS page: the NAS side stays, so the address does.
    const mapped = { ...nas, nasHttpsPort: 9000 }
    const m = portsMove(v, mapped, ports(8484, 8485, 8484, 9000), ports(8484, 9443, 8484, 9000), {
      href: 'https://nas.local:9000/',
    })
    expect(m).toMatchObject({
      before: 'https://nas.local:9000/',
      after: 'https://nas.local:9000/',
      addressChanges: false,
      pageAfter: null,
    })
    // Its own address: the port itself; 80 is not written.
    const own: PackagePorts = { ...nas, mode: 'own', addressing: 'fixed', httpPort: 8080 }
    const o = portsMove(
      view(['http://192.0.2.50:8080/']),
      own,
      ports(8080, 443, null, null),
      ports(80, 443, null, null),
      { href: 'http://192.0.2.50:8080/' },
    )
    expect(o.after).toBe('http://192.0.2.50/')
    expect(o.pageAfter).toBe('http://192.0.2.50/')
  })

  it('says how long the website is away', () => {
    expect(outage(nas)).toBe('half_minute')
    expect(outage(null)).toBe('half_minute')
    expect(outage({ ...nas, mode: 'own', addressing: 'fixed' })).toBe('minute')
    expect(outage({ ...nas, mode: 'own', addressing: 'dhcp' })).toBe('minutes')
  })

  it('follows a change and shows a recent outcome', () => {
    const change: PortChange = {
      id: 'p1',
      state: 'moving',
      step: 'verify',
      from: ports(8484, 8485, 8484, 8485),
      to: ports(8484, 9443, 8484, 9443),
      startedAt: '2026-11-28T03:02:40Z',
      startedBy: null,
      stoppedAt: '2026-11-28T03:02:41Z',
      restartedAt: null,
      finishedAt: null,
      downSeconds: null,
      pausedSyncs: 0,
      failure: null,
      log: [],
    }
    expect(moveStep({ ...change, state: 'starting' }, false)).toBe(1)
    // Last heard while starting, then away: the container is being created again.
    expect(moveStep({ ...change, state: 'starting' }, true)).toBe(2)
    expect(moveStep(change, false)).toBe(2)
    expect(moveStep({ ...change, state: 'succeeded' }, false)).toBe(4)
    const at = Date.parse('2026-11-28T03:03:30Z')
    const done = { ...change, state: 'succeeded' as const, finishedAt: '2026-11-28T03:03:29Z' }
    expect(recentOutcome(change, at)).toBe(false)
    expect(recentOutcome(done, at)).toBe(true)
    expect(recentOutcome(done, at + 16 * 60_000)).toBe(false)
  })
})
