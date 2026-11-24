/**
 * Whether this address can use passkeys. Browsers offer them only in a
 * secure context (HTTPS, or `localhost`) and only for a host name: an IP
 * address is refused even where it counts as secure (`127.0.0.1`), so the
 * website explains that instead of hiding the feature.
 */
export type PasskeyAvailability =
  /** Passkeys work here. */
  | 'available'
  /** Opened by an IP address: passkeys need a host name. */
  | 'needs-host-name'
  /** Plain HTTP on a host other than localhost: passkeys need HTTPS. */
  | 'needs-https'
  /** The browser has no WebAuthn at all. */
  | 'unsupported'

export interface PasskeyEnvironment {
  /** `location.protocol`, such as `https:`. */
  protocol: string
  /** `location.hostname`: `photos.example.com`, `192.168.1.10`, `[::1]`. */
  hostname: string
  /** `window.isSecureContext`. */
  secureContext: boolean
  /** Whether the browser has `PublicKeyCredential` and `navigator.credentials`. */
  webAuthn: boolean
}

/** An IPv4 address in dotted form, or an IPv6 address (with or without brackets). */
export function isIpAddress(hostname: string): boolean {
  const host = hostname.replace(/^\[|\]$/g, '')
  if (host.includes(':')) return true
  return /^\d{1,3}(\.\d{1,3}){3}$/.test(host)
}

/** `localhost` and its subdomains, which browsers treat as secure over HTTP. */
export function isLocalhost(hostname: string): boolean {
  const host = hostname.toLowerCase().replace(/\.$/, '')
  return host === 'localhost' || host.endsWith('.localhost')
}

export function passkeyAvailability(env: PasskeyEnvironment): PasskeyAvailability {
  if (isIpAddress(env.hostname)) return 'needs-host-name'
  const secure = env.protocol === 'https:' || isLocalhost(env.hostname)
  if (!secure || !env.secureContext) return 'needs-https'
  if (!env.webAuthn) return 'unsupported'
  return 'available'
}

/** This page's availability. */
export function currentPasskeyAvailability(): PasskeyAvailability {
  return passkeyAvailability({
    protocol: window.location.protocol,
    hostname: window.location.hostname,
    secureContext: window.isSecureContext,
    webAuthn:
      typeof window.PublicKeyCredential === 'function' &&
      'credentials' in navigator &&
      typeof navigator.credentials.get === 'function',
  })
}
