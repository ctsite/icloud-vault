/**
 * A video element seen from React: its state (from its events), the
 * actions on it, the keys Space, M and F, and whether the pointer has
 * rested (the viewer's controls fade while a video plays).
 */
import { useCallback, useEffect, useState, useSyncExternalStore } from 'react'

/** `m:ss`, or `h:mm:ss` past an hour. */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0))
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const rest = String(s % 60).padStart(2, '0')
  return h ? `${String(h)}:${String(m).padStart(2, '0')}:${rest}` : `${String(m)}:${rest}`
}

export interface VideoState {
  paused: boolean
  current: number
  duration: number
  muted: boolean
  rate: number
}

const none: VideoState = { paused: true, current: 0, duration: 0, muted: false, rate: 1 }
const events = [
  'play',
  'pause',
  'ended',
  'timeupdate',
  'durationchange',
  'loadedmetadata',
  'volumechange',
  'ratechange',
  'seeked',
]
const cache = new WeakMap<HTMLVideoElement, VideoState>()

/** Reads the element into the cache; the same object while nothing changed. */
function refresh(video: HTMLVideoElement): VideoState {
  const next: VideoState = {
    paused: video.paused || video.ended,
    current: video.currentTime,
    duration: Number.isFinite(video.duration) ? video.duration : 0,
    muted: video.muted,
    rate: video.playbackRate,
  }
  const old = cache.get(video)
  if (
    old?.paused === next.paused &&
    old.current === next.current &&
    old.duration === next.duration &&
    old.muted === next.muted &&
    old.rate === next.rate
  ) {
    return old
  }
  cache.set(video, next)
  return next
}

/**
 * A video element's state, kept up to date from its events. The element is
 * read only when one of them fires, never on a render: while a video plays,
 * WebKit (every browser on iPhone) answers each read of `currentTime` with
 * a later time, so a state read at each render would never be the same
 * twice and React would render again until it gave up.
 */
export function useVideoState(video: HTMLVideoElement | null): VideoState {
  const subscribe = useCallback(
    (onChange: () => void) => {
      if (!video) return () => undefined
      const before = cache.get(video)
      const onEvent = () => {
        refresh(video)
        onChange()
      }
      for (const name of events) video.addEventListener(name, onEvent)
      // What happened before the listeners were there.
      if (refresh(video) !== before) onChange()
      return () => {
        for (const name of events) video.removeEventListener(name, onEvent)
      }
    },
    [video],
  )
  return useSyncExternalStore(
    subscribe,
    () => (video ? (cache.get(video) ?? refresh(video)) : none),
    () => none,
  )
}

export function togglePlay(video: HTMLVideoElement | null): void {
  if (!video) return
  if (video.paused || video.ended) void video.play().catch(() => undefined)
  else video.pause()
}

export function toggleMuted(video: HTMLVideoElement | null): void {
  if (video) video.muted = !video.muted
}

/** Moves to a time, within the video. */
export function seek(video: HTMLVideoElement | null, seconds: number): void {
  if (!video) return
  const end = Number.isFinite(video.duration) ? video.duration : seconds
  video.currentTime = Math.max(0, Math.min(end, seconds))
}

export function setSpeed(video: HTMLVideoElement | null, rate: number): void {
  if (video) video.playbackRate = rate
}

/**
 * The viewer full screen, with its own controls (the video alone would have
 * none). iPhone puts no element of a page full screen, only a video in its
 * own player.
 */
export function toggleFullScreen(video: HTMLVideoElement | null): void {
  if (!video) return
  if (document.fullscreenElement) {
    void document.exitFullscreen().catch(() => undefined)
    return
  }
  const target = video.closest('main') ?? video
  if ('requestFullscreen' in target) {
    void target.requestFullscreen().catch(() => undefined)
    return
  }
  const own = video as HTMLVideoElement & { webkitEnterFullscreen?: () => void }
  own.webkitEnterFullscreen?.()
}

/**
 * Whether the pointer and the keys have rested for `ms` while `active`
 * (a video playing). Any movement, key or tap wakes the controls.
 */
export function useIdle(active: boolean, ms = 3000): boolean {
  const [idle, setIdle] = useState(false)
  const [stamp, setStamp] = useState(0)
  useEffect(() => {
    if (!active) return
    const timer = window.setTimeout(() => setIdle(true), ms)
    return () => window.clearTimeout(timer)
  }, [active, ms, stamp])
  useEffect(() => {
    if (!active) return
    const wake = () => {
      setIdle(false)
      setStamp((n) => n + 1)
    }
    const names = ['pointermove', 'pointerdown', 'keydown'] as const
    for (const name of names) window.addEventListener(name, wake)
    return () => {
      for (const name of names) window.removeEventListener(name, wake)
    }
  }, [active])
  return active && idle
}

/** Space, M and F for the video, unless a field or a control has the key. */
export function useVideoKeys(video: HTMLVideoElement | null, enabled: boolean): void {
  useEffect(() => {
    if (!video || !enabled) return
    const onKey = (event: KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return
      const target = event.target as HTMLElement | null
      if (target?.closest('input, textarea, select, button, a, [role="menu"], [role="dialog"]')) {
        return
      }
      const key = event.key.toLowerCase()
      if (key === ' ') togglePlay(video)
      else if (key === 'm') toggleMuted(video)
      else if (key === 'f') toggleFullScreen(video)
      else return
      event.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [video, enabled])
}
