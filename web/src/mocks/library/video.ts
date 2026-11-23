/**
 * The mock's videos: short clips drawn on a canvas, encoded in the page with
 * WebCodecs (VP8) and packed into a WebM file with a duration and cues, so a
 * `<video>` element can play and seek them like the server's renditions. No
 * footage and no network: each clip is made once, when first asked for.
 *
 * The real server sends H.264 in MP4 (or Apple's own renditions); the
 * contract carries the type with each URL, so the website does not care.
 */

export interface ClipSpec {
  width: number
  height: number
  durationMs: number
  /** The scene's colour (the item's dominant colour). */
  color: string
  /** Seeds where the sun starts. */
  seed: number
}

/** Whether this browser can make clips (WebCodecs with VP8). */
export function canMakeClips(): boolean {
  return typeof VideoEncoder !== 'undefined' && typeof OffscreenCanvas !== 'undefined'
}

// ---------------------------------------------------------------------------
// EBML (Matroska / WebM) writing

type Element = Uint8Array

function concat(parts: readonly Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0))
  let at = 0
  for (const part of parts) {
    out.set(part, at)
    at += part.length
  }
  return out
}

function idBytes(id: number): Uint8Array {
  const bytes: number[] = []
  for (let v = id; v > 0; v = Math.floor(v / 256)) bytes.unshift(v % 256)
  return Uint8Array.from(bytes)
}

/** An element size as an 8-byte EBML number (always 8 bytes, so sizes are easy to predict). */
function size8(n: number): Uint8Array {
  const out = new Uint8Array(8)
  out[0] = 0x01
  let v = n
  for (let i = 7; i >= 1; i -= 1) {
    out[i] = v % 256
    v = Math.floor(v / 256)
  }
  return out
}

function el(id: number, ...children: Uint8Array[]): Element {
  const body = concat(children)
  return concat([idBytes(id), size8(body.length), body])
}

function uint(id: number, value: number, bytes = 0): Element {
  const out: number[] = []
  for (let v = value; v > 0; v = Math.floor(v / 256)) out.unshift(v % 256)
  while (out.length < Math.max(1, bytes)) out.unshift(0)
  return el(id, Uint8Array.from(out))
}

function float(id: number, value: number): Element {
  const out = new Uint8Array(8)
  new DataView(out.buffer).setFloat64(0, value)
  return el(id, out)
}

function text(id: number, value: string): Element {
  return el(id, new TextEncoder().encode(value))
}

export interface EncodedFrame {
  /** Milliseconds from the start. */
  timeMs: number
  key: boolean
  data: Uint8Array
}

/**
 * A WebM file with one VP8 video track. A cluster starts at each key frame;
 * the cues list them, and a seek head points to the cues, so players can seek
 * at once.
 */
export function webm(
  frames: readonly EncodedFrame[],
  width: number,
  height: number,
  durationMs: number,
): Uint8Array {
  const header = el(
    0x1a45dfa3,
    uint(0x4286, 1),
    uint(0x42f7, 1),
    uint(0x42f2, 4),
    uint(0x42f3, 8),
    text(0x4282, 'webm'),
    uint(0x4287, 2),
    uint(0x4285, 2),
  )
  const info = el(
    0x1549a966,
    uint(0x2ad7b1, 1_000_000),
    text(0x4d80, 'icloud-vault mock'),
    text(0x5741, 'icloud-vault mock'),
    float(0x4489, durationMs),
  )
  const tracks = el(
    0x1654ae6b,
    el(
      0xae,
      uint(0xd7, 1),
      uint(0x73c5, 1),
      uint(0x83, 1),
      uint(0x9c, 0),
      text(0x86, 'V_VP8'),
      el(0xe0, uint(0xb0, width), uint(0xba, height)),
    ),
  )
  const clusters: { timeMs: number; bytes: Uint8Array }[] = []
  let current: { timeMs: number; blocks: Uint8Array[] } | null = null
  const flush = () => {
    if (current) {
      clusters.push({
        timeMs: current.timeMs,
        bytes: el(0x1f43b675, uint(0xe7, current.timeMs), ...current.blocks),
      })
    }
  }
  for (const frame of frames) {
    if (frame.key || !current) {
      flush()
      current = { timeMs: Math.round(frame.timeMs), blocks: [] }
    }
    const relative = Math.round(frame.timeMs) - current.timeMs
    const head = new Uint8Array(4)
    head[0] = 0x81 // track 1
    new DataView(head.buffer).setInt16(1, relative)
    head[3] = frame.key ? 0x80 : 0x00
    current.blocks.push(el(0xa3, head, frame.data))
  }
  flush()
  // Positions are relative to the segment's data. The seek head has a fixed
  // size (8-byte positions), so every position is known before writing.
  const seekEntry = (id: number, position: number) =>
    el(0x4dbb, el(0x53ab, idBytes(id)), uint(0x53ac, position, 8))
  const seekHeadSize = el(
    0x114d9b74,
    seekEntry(0x1549a966, 0),
    seekEntry(0x1654ae6b, 0),
    seekEntry(0x1c53bb6b, 0),
  ).length
  const infoAt = seekHeadSize
  const tracksAt = infoAt + info.length
  let at = tracksAt + tracks.length
  const cuePoints: Uint8Array[] = []
  for (const cluster of clusters) {
    cuePoints.push(el(0xbb, uint(0xb3, cluster.timeMs), el(0xb7, uint(0xf7, 1), uint(0xf1, at, 8))))
    at += cluster.bytes.length
  }
  const cues = el(0x1c53bb6b, ...cuePoints)
  const seekHead = el(
    0x114d9b74,
    seekEntry(0x1549a966, infoAt),
    seekEntry(0x1654ae6b, tracksAt),
    seekEntry(0x1c53bb6b, at),
  )
  const segment = el(0x18538067, seekHead, info, tracks, ...clusters.map((c) => c.bytes), cues)
  return concat([header, segment])
}

// ---------------------------------------------------------------------------
// Drawing and encoding

function draw(
  ctx: OffscreenCanvasRenderingContext2D,
  spec: ClipSpec,
  width: number,
  height: number,
  progress: number,
): void {
  const sky = ctx.createLinearGradient(0, 0, 0, height)
  sky.addColorStop(0, spec.color)
  sky.addColorStop(1, '#1d2a2e')
  ctx.fillStyle = sky
  ctx.fillRect(0, 0, width, height)
  const start = (spec.seed % 1000) / 1000
  const x = width * (0.1 + ((start + progress * 0.8) % 1) * 0.8)
  const y = height * (0.45 - Math.sin(progress * Math.PI) * 0.25)
  ctx.globalAlpha = 0.85
  ctx.fillStyle = '#f6e7c8'
  ctx.beginPath()
  ctx.arc(x, y, Math.min(width, height) * 0.09, 0, Math.PI * 2)
  ctx.fill()
  ctx.globalAlpha = 0.35
  ctx.fillStyle = '#000000'
  ctx.beginPath()
  ctx.moveTo(0, height)
  for (let i = 0; i <= 6; i += 1) {
    const hx = (i / 6) * width
    const hy = height * (0.72 + Math.sin(i * 1.7 + spec.seed) * 0.06)
    ctx.lineTo(hx, hy)
  }
  ctx.lineTo(width, height)
  ctx.closePath()
  ctx.fill()
  ctx.globalAlpha = 1
  // A thin bar along the bottom shows where in the clip a frame is.
  ctx.fillStyle = 'rgba(255, 255, 255, 0.55)'
  ctx.fillRect(0, height - 4, width * progress, 4)
}

/** The clip's pixel size: small (a stand-in), even, the item's aspect ratio. */
export function clipSize(width: number, height: number): { width: number; height: number } {
  const long = 480
  const scale = long / Math.max(width, height)
  const even = (n: number) => Math.max(2, Math.round((n * scale) / 2) * 2)
  return { width: even(width), height: even(height) }
}

/** Frames per second: smooth for short clips, sparse for long ones (at most 150 frames). */
export function clipRate(durationMs: number): number {
  return Math.max(1, Math.min(12, Math.floor(150 / Math.max(1, durationMs / 1000))))
}

/** Draws and encodes a clip; resolves to a WebM file. */
export async function makeClip(spec: ClipSpec): Promise<Uint8Array> {
  const { width, height } = clipSize(spec.width, spec.height)
  const fps = clipRate(spec.durationMs)
  const count = Math.max(2, Math.round((spec.durationMs / 1000) * fps))
  const frameUs = Math.round(1_000_000 / fps)
  const canvas = new OffscreenCanvas(width, height)
  const ctx = canvas.getContext('2d')
  if (!ctx) throw new Error('no 2d context')
  const frames: EncodedFrame[] = []
  let failure: unknown = null
  const encoder = new VideoEncoder({
    output: (chunk) => {
      const data = new Uint8Array(chunk.byteLength)
      chunk.copyTo(data)
      frames.push({ timeMs: chunk.timestamp / 1000, key: chunk.type === 'key', data })
    },
    error: (error) => {
      failure = error
    },
  })
  encoder.configure({ codec: 'vp8', width, height, bitrate: 600_000, framerate: fps })
  for (let i = 0; i < count; i += 1) {
    draw(ctx, spec, width, height, i / (count - 1))
    const frame = new VideoFrame(canvas, { timestamp: i * frameUs, duration: frameUs })
    // A key frame each second, so seeking lands quickly.
    encoder.encode(frame, { keyFrame: i % fps === 0 })
    frame.close()
  }
  await encoder.flush()
  encoder.close()
  if (failure) throw failure instanceof Error ? failure : new Error('the video encoder failed')
  frames.sort((a, b) => a.timeMs - b.timeMs)
  return webm(frames, width, height, (count * frameUs) / 1000)
}

const clips = new Map<string, Promise<Uint8Array>>()

/** A clip, made once and kept (the last few). */
export function clipFor(key: string, spec: ClipSpec): Promise<Uint8Array> {
  let clip = clips.get(key)
  if (!clip) {
    if (clips.size >= 12) {
      const oldest = clips.keys().next().value
      if (oldest !== undefined) clips.delete(oldest)
    }
    clip = makeClip(spec)
    clips.set(key, clip)
    clip.catch(() => clips.delete(key))
  }
  return clip
}

/** Answers a `Range: bytes=a-b` request on a file: the part and its headers, or the whole file. */
export function byteRange(
  data: Uint8Array,
  range: string | null,
): { status: 200 | 206 | 416; body: Uint8Array; headers: Record<string, string> } {
  const total = data.length
  const match = range ? /^bytes=(\d*)-(\d*)$/.exec(range.trim()) : null
  if (!match) {
    return {
      status: 200,
      body: data,
      headers: { 'Accept-Ranges': 'bytes', 'Content-Length': String(total) },
    }
  }
  let start: number
  let end: number
  if (match[1] === '' && match[2] !== '') {
    // The last n bytes.
    start = Math.max(0, total - Number(match[2]))
    end = total - 1
  } else {
    start = Number(match[1])
    end = match[2] === '' ? total - 1 : Math.min(total - 1, Number(match[2]))
  }
  if (Number.isNaN(start) || start >= total || end < start) {
    return {
      status: 416,
      body: new Uint8Array(),
      headers: { 'Content-Range': `bytes */${total}` },
    }
  }
  const body = data.slice(start, end + 1)
  return {
    status: 206,
    body,
    headers: {
      'Accept-Ranges': 'bytes',
      'Content-Range': `bytes ${start}-${end}/${total}`,
      'Content-Length': String(body.length),
    },
  }
}
