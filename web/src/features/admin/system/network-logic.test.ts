import { describe, expect, it } from 'vitest'

import {
  afterApply,
  certificateInput,
  changedFields,
  commonName,
  draftOf,
  draftProblems,
  movedLocation,
  parsePort,
  settingsFrom,
} from './network-logic'
import { spaceTone } from './sections'

import type { NetworkSettings, NetworkView } from '@/api/types'

const stored: NetworkSettings = {
  httpPort: 8080,
  httpsEnabled: true,
  httpsPort: 8443,
  certificatePath: '/data/tls/fullchain.pem',
  privateKeyPath: '/data/tls/privkey.pem',
  redirectHttpToHttps: true,
  trustedProxies: ['10.0.0.0/8'],
}

function view(settings: NetworkSettings, host = 'nas.local'): NetworkView {
  const redirect = settings.httpsEnabled && settings.redirectHttpToHttps
  return {
    settings,
    effective: {
      http: { port: settings.httpPort, address: '0.0.0.0' },
      https: settings.httpsEnabled ? { port: settings.httpsPort, address: '0.0.0.0' } : null,
      certificate: null,
      redirectHttpToHttps: redirect,
      trustedProxies: settings.trustedProxies,
    },
    overriddenByEnvironment: [],
    problems: [],
    certificateCheckSeconds: 5,
    certificateWarningDays: 30,
    urls: [
      ...(settings.httpsEnabled ? [`https://${host}:${settings.httpsPort}/`] : []),
      ...(redirect ? [] : [`http://${host}:${settings.httpPort}/`]),
    ],
  }
}

describe('the network form', () => {
  it('counts the fields that differ from what is stored', () => {
    const draft = {
      ...draftOf(stored),
      httpsPort: '9443',
      certificatePath: ' /data/tls/fullchain.pem ',
    }
    expect(changedFields(draft, stored)).toEqual(['httpsPort'])
    expect(changedFields(draftOf(stored), stored)).toEqual([])
  })

  it('reads ports as whole numbers from 1 to 65535', () => {
    expect(parsePort('8443')).toBe(8443)
    expect(parsePort(' 80 ')).toBe(80)
    for (const bad of ['0', '65536', '84a', '', '-1', '8.5']) expect(parsePort(bad)).toBeNull()
  })

  it('finds what the server would refuse before sending', () => {
    expect(draftProblems(draftOf(stored))).toEqual({})
    expect(draftProblems({ ...draftOf(stored), httpsPort: '8080' })).toEqual({
      httpsPort: 'ports_equal',
    })
    expect(
      draftProblems({
        ...draftOf(stored),
        httpPort: 'x',
        certificatePath: '',
        privateKeyPath: 'key.pem',
      }),
    ).toEqual({
      httpPort: 'port_invalid',
      certificatePath: 'path_required',
      privateKeyPath: 'path_not_absolute',
    })
    // Without HTTPS only the HTTP port matters.
    expect(draftProblems({ ...draftOf(stored), httpsEnabled: false, certificatePath: '' })).toEqual(
      {},
    )
  })

  it('sends the whole settings object, keeping what the page does not show', () => {
    const sent = settingsFrom({ ...draftOf(stored), httpsPort: '9443' }, stored)
    expect(sent).toEqual({ ...stored, httpsPort: 9443 })
    expect(Object.keys(sent).sort()).toEqual(Object.keys(stored).sort())
    // No redirect without HTTPS; empty paths are null.
    const off = settingsFrom(
      { ...draftOf(stored), httpsEnabled: false, certificatePath: ' ', redirectHttpToHttps: true },
      stored,
    )
    expect(off).toMatchObject({
      httpsEnabled: false,
      redirectHttpToHttps: false,
      certificatePath: null,
    })
  })

  it('marks the key for key problems and a mismatch, the certificate otherwise', () => {
    expect(certificateInput('tls.key_mismatch', 'certificatePath')).toBe('privateKeyPath')
    expect(certificateInput('tls.key_unreadable', 'privateKeyPath')).toBe('privateKeyPath')
    expect(certificateInput('tls.certificate_expired', 'certificatePath')).toBe('certificatePath')
    expect(certificateInput('tls.path_not_absolute', 'privateKeyPath')).toBe('privateKeyPath')
  })

  it('shows the issuer by its common name', () => {
    expect(commonName('CN=Example CA, O=Example Trust')).toBe('Example CA')
    expect(commonName('C=US, O=Example, CN=R11')).toBe('R11')
    expect(commonName('O=No name')).toBe('O=No name')
  })

  it('says how full a disk is', () => {
    expect(spaceTone({ totalBytes: 100, freeBytes: 50 })).toBe('ok')
    expect(spaceTone({ totalBytes: 100, freeBytes: 3 })).toBe('warn')
    expect(spaceTone({ totalBytes: 100, freeBytes: 0.5 })).toBe('err')
  })
})

describe('after applying', () => {
  const before = view(stored)

  it('stays when this connection still works, and shows a new address', () => {
    const after = view({ ...stored, httpsPort: 9443 })
    expect(afterApply(before, after, 'http:')).toEqual({
      newAddress: 'https://nas.local:9443/',
      move: false,
    })
    expect(afterApply(before, view(stored), 'https:')).toEqual({ newAddress: null, move: false })
  })

  it('moves when the listener this page uses closes', () => {
    const after = view({ ...stored, httpsPort: 9443 })
    expect(afterApply(before, after, 'https:')).toEqual({
      newAddress: 'https://nas.local:9443/',
      move: true,
    })
    const plain = { ...stored, httpsEnabled: false, redirectHttpToHttps: false }
    const http = view(plain)
    expect(afterApply(http, view({ ...plain, httpPort: 8090 }), 'http:')).toEqual({
      newAddress: 'http://nas.local:8090/',
      move: true,
    })
    // Turning the redirect on sends plain HTTP elsewhere.
    expect(afterApply(http, view({ ...stored }), 'http:').move).toBe(true)
  })

  it('moves within the same scheme when it can, keeping the sign-in', () => {
    const both = { ...stored, redirectHttpToHttps: false }
    const https = view({ ...both, httpsPort: 9443 })
    const moved = view({ ...both, httpsPort: 9443, httpPort: 8090 })
    expect(afterApply(https, moved, 'http:')).toEqual({
      newAddress: 'http://nas.local:8090/',
      move: true,
    })
  })

  it('keeps the page and its query at the new address', () => {
    expect(
      movedLocation('https://nas.local:9443/', {
        pathname: '/admin/system/network',
        search: '?a=1',
      }),
    ).toBe('https://nas.local:9443/admin/system/network?a=1')
  })
})
