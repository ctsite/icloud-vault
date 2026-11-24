import { describe, expect, it } from 'vitest'

import { isIpAddress, isLocalhost, passkeyAvailability } from './passkey-availability'

const at = (url: string, secureContext?: boolean, webAuthn = true) => {
  const { protocol, hostname } = new URL(url)
  return passkeyAvailability({
    protocol,
    hostname,
    secureContext: secureContext ?? (protocol === 'https:' || isLocalhost(hostname)),
    webAuthn,
  })
}

describe('passkeyAvailability', () => {
  it('works over HTTPS at a host name', () => {
    expect(at('https://photos.example.com/')).toBe('available')
    expect(at('https://nas.local:8443/me')).toBe('available')
  })

  it('counts localhost as secure, over plain HTTP too', () => {
    expect(at('http://localhost:8484/')).toBe('available')
    expect(at('http://vault.localhost:8484/')).toBe('available')
  })

  it('needs HTTPS at any other host name', () => {
    expect(at('http://nas.local:8484/')).toBe('needs-https')
    expect(at('http://photos.example.com/')).toBe('needs-https')
    // A page the browser does not treat as secure, whatever the address says.
    expect(at('https://photos.example.com/', false)).toBe('needs-https')
  })

  it('needs a host name instead of an IP address, even where the browser counts it secure', () => {
    expect(at('http://192.168.1.10:8484/')).toBe('needs-host-name')
    expect(at('https://192.168.1.10:8443/')).toBe('needs-host-name')
    expect(at('http://127.0.0.1:8484/', true)).toBe('needs-host-name')
    expect(at('http://[::1]:8484/', true)).toBe('needs-host-name')
    expect(at('https://[2001:db8::1]/')).toBe('needs-host-name')
  })

  it('says so when the browser has no WebAuthn', () => {
    expect(at('https://photos.example.com/', true, false)).toBe('unsupported')
  })
})

describe('isIpAddress and isLocalhost', () => {
  it('tell addresses from names', () => {
    expect(isIpAddress('10.0.0.2')).toBe(true)
    expect(isIpAddress('::1')).toBe(true)
    expect(isIpAddress('[fe80::1]')).toBe(true)
    expect(isIpAddress('photos.example.com')).toBe(false)
    expect(isIpAddress('1.2.3.example')).toBe(false)
    expect(isLocalhost('LOCALHOST')).toBe(true)
    expect(isLocalhost('localhost.')).toBe(true)
    expect(isLocalhost('notlocalhost')).toBe(false)
  })
})
