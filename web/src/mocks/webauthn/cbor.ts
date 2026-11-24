/**
 * Just enough CBOR (RFC 8949) for WebAuthn: the attestation object and COSE
 * keys. Unsigned and negative integers, byte and text strings, arrays, maps
 * (as `Map`, since COSE keys are integers), and false, true, null. No
 * indefinite lengths, tags or floats, which WebAuthn does not use.
 */
export type CborValue =
  number | Uint8Array | string | CborValue[] | Map<CborValue, CborValue> | boolean | null

export class CborError extends Error {}

/** Reads one item at `offset`; returns it and where the next one starts. */
export function decodeCbor(bytes: Uint8Array, offset = 0): { value: CborValue; end: number } {
  let at = offset
  const need = (n: number) => {
    if (at + n > bytes.length) throw new CborError('CBOR: truncated')
  }
  const byte = () => {
    need(1)
    return bytes[at++] ?? 0
  }
  const argument = (info: number): number => {
    if (info < 24) return info
    const size = info === 24 ? 1 : info === 25 ? 2 : info === 26 ? 4 : info === 27 ? 8 : 0
    if (size === 0) throw new CborError(`CBOR: unsupported length ${info}`)
    need(size)
    let value = 0
    for (let i = 0; i < size; i += 1) value = value * 256 + (bytes[at++] ?? 0)
    if (!Number.isSafeInteger(value)) throw new CborError('CBOR: number too large')
    return value
  }
  const item = (): CborValue => {
    const initial = byte()
    const major = initial >> 5
    const info = initial & 0x1f
    switch (major) {
      case 0:
        return argument(info)
      case 1:
        return -1 - argument(info)
      case 2: {
        const length = argument(info)
        need(length)
        const value = bytes.slice(at, at + length)
        at += length
        return value
      }
      case 3: {
        const length = argument(info)
        need(length)
        const value = new TextDecoder('utf-8', { fatal: true }).decode(
          bytes.subarray(at, at + length),
        )
        at += length
        return value
      }
      case 4: {
        const length = argument(info)
        const list: CborValue[] = []
        for (let i = 0; i < length; i += 1) list.push(item())
        return list
      }
      case 5: {
        const length = argument(info)
        const map = new Map<CborValue, CborValue>()
        for (let i = 0; i < length; i += 1) {
          const key = item()
          map.set(key, item())
        }
        return map
      }
      case 7:
        if (info === 20) return false
        if (info === 21) return true
        if (info === 22) return null
        throw new CborError(`CBOR: unsupported simple value ${info}`)
      default:
        throw new CborError(`CBOR: unsupported major type ${major}`)
    }
  }
  const value = item()
  return { value, end: at }
}

/** The whole input as one item; anything after it is an error. */
export function decodeCborAll(bytes: Uint8Array): CborValue {
  const { value, end } = decodeCbor(bytes)
  if (end !== bytes.length) throw new CborError('CBOR: bytes left over')
  return value
}

/** Encodes the same subset (for tests that act as an authenticator). */
export function encodeCbor(value: CborValue): Uint8Array {
  const out: number[] = []
  const head = (major: number, n: number) => {
    if (n < 24) out.push((major << 5) | n)
    else if (n < 0x100) out.push((major << 5) | 24, n)
    else if (n < 0x10000) out.push((major << 5) | 25, n >> 8, n & 0xff)
    else out.push((major << 5) | 26, (n >>> 24) & 0xff, (n >> 16) & 0xff, (n >> 8) & 0xff, n & 0xff)
  }
  const write = (v: CborValue) => {
    if (typeof v === 'number') {
      if (v >= 0) head(0, v)
      else head(1, -1 - v)
    } else if (v instanceof Uint8Array) {
      head(2, v.length)
      out.push(...v)
    } else if (typeof v === 'string') {
      const text = new TextEncoder().encode(v)
      head(3, text.length)
      out.push(...text)
    } else if (Array.isArray(v)) {
      head(4, v.length)
      v.forEach(write)
    } else if (v instanceof Map) {
      head(5, v.size)
      for (const [key, entry] of v) {
        write(key)
        write(entry)
      }
    } else if (v === false) out.push(0xf4)
    else if (v === true) out.push(0xf5)
    else out.push(0xf6)
  }
  write(value)
  return Uint8Array.from(out)
}
