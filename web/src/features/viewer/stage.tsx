/**
 * The stage: the photo or video, fitted to the space and drawn on black.
 * Photos zoom (wheel, pinch, double-click or double-tap, + and -) and pan
 * when zoomed (drag); a swipe moves to another item, up opens the info, down
 * closes. A Live Photo plays while a finger holds it (or from the viewer's
 * button), with how far it is and its sound in a badge, and a line along
 * the bottom. A video has the viewer's own controls (media-controls.tsx).
 * Integrations' face and object boxes can be drawn over the photo.
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import type { ShownBox } from './annotations'
import { togglePlay } from './video'
import { Gestures, type PointerSample, type SwipeDirection } from './gestures'
import {
  boxStyle,
  pickWidth,
  clampView,
  fit,
  fitted,
  maxScale,
  stepZoom,
  toggleZoom,
  wheelFactor,
  zoomAt,
  type Point,
  type Size,
  type View,
} from './zoom'

import type { AssetDetail, AssetSummary } from '@/api/types'
import { LivePhotoIcon, MutedIcon, VolumeIcon } from '@/components/icons/icons'
import { cn } from '@/lib/utils'

/** How long a finger holds a Live Photo before it plays. */
const holdMs = 320

export interface StageProps {
  item: AssetSummary
  detail: AssetDetail | undefined
  /** The photo's text alternative. */
  label: string
  boxes: readonly ShownBox[]
  livePlaying: boolean
  onLive: (playing: boolean) => void
  /** The Live Photo's sound: off unless the person turns it on (a hover is no gesture). */
  liveMuted: boolean
  onLiveMuted: (muted: boolean) => void
  /** Given the video element of a video, for the viewer's controls. */
  onVideo?: (video: HTMLVideoElement | null) => void
  onSwipe: (direction: SwipeDirection) => void
  /** Keys reach the stage (no menu or dialog open). */
  keysActive: boolean
  /** Told the stage's size, so the page can preload previews at the size it will show. */
  onSize?: (size: Size) => void
  className?: string
}

function useSize(ref: React.RefObject<HTMLElement | null>): Size {
  const [size, setSize] = useState<Size>({ width: 0, height: 0 })
  useLayoutEffect(() => {
    const node = ref.current
    if (!node) return
    const measure = () => {
      const rect = node.getBoundingClientRect()
      setSize((old) =>
        old.width === rect.width && old.height === rect.height
          ? old
          : { width: rect.width, height: rect.height },
      )
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    return () => observer.disconnect()
  }, [ref])
  return size
}

export function Stage({
  item,
  detail,
  label,
  boxes,
  livePlaying,
  onLive,
  liveMuted,
  onLiveMuted,
  onVideo,
  onSwipe,
  keysActive,
  onSize,
  className,
}: StageProps) {
  const { t } = useTranslation()
  const [liveTime, setLiveTime] = useState({ current: 0, duration: 0 })
  const stageRef = useRef<HTMLDivElement>(null)
  const liveRef = useRef<HTMLVideoElement>(null)
  const stage = useSize(stageRef)
  useEffect(() => {
    if (stage.width > 0) onSize?.(stage)
  }, [stage, onSize])
  const box = useMemo(
    () => fit({ width: item.width, height: item.height }, stage),
    [item.width, item.height, stage],
  )
  const max = maxScale({ width: item.width, height: item.height }, box)
  const [view, setView] = useState<View>(fitted)
  const [drag, setDrag] = useState<Point>({ x: 0, y: 0 })
  const video = item.kind === 'video'
  const zoomable = !video
  const liveVideo = detail?.renditions.liveVideo ?? null

  // Keep the view in bounds when the stage changes size.
  const shown = useMemo(() => clampView(view, box, stage, max), [view, box, stage, max])

  const geometry = useRef({ view: shown, box, stage, max })
  useEffect(() => {
    geometry.current = { view: shown, box, stage, max }
  }, [shown, box, stage, max])

  const pointFrom = useCallback((clientX: number, clientY: number): Point => {
    const rect = stageRef.current?.getBoundingClientRect()
    if (!rect) return { x: 0, y: 0 }
    return { x: clientX - rect.left - rect.width / 2, y: clientY - rect.top - rect.height / 2 }
  }, [])

  // The wheel zooms. A native listener, so it can stop the page from scrolling.
  useEffect(() => {
    const node = stageRef.current
    if (!node || !zoomable) return
    const onWheel = (event: WheelEvent) => {
      event.preventDefault()
      const g = geometry.current
      const at = pointFrom(event.clientX, event.clientY)
      setView(zoomAt(g.view, wheelFactor(event.deltaY, event.deltaMode), at, g.box, g.stage, g.max))
    }
    node.addEventListener('wheel', onWheel, { passive: false })
    return () => node.removeEventListener('wheel', onWheel)
  }, [zoomable, pointFrom])

  // + and - zoom about the centre, 0 fits again.
  useEffect(() => {
    if (!zoomable || !keysActive) return
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return
      const target = event.target as HTMLElement | null
      if (target?.closest('input, textarea, select, video, [role="menu"], [role="dialog"]')) return
      const g = geometry.current
      if (event.key === '+' || event.key === '=')
        setView(stepZoom(g.view, 1, g.box, g.stage, g.max))
      else if (event.key === '-' || event.key === '_') {
        setView(stepZoom(g.view, -1, g.box, g.stage, g.max))
      } else if (event.key === '0') setView(fitted)
      else return
      event.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [zoomable, keysActive])

  // Gestures.
  const [gestures] = useState(() => new Gestures(geometry))
  const hold = useRef<{ timer: number; playing: boolean } | null>(null)
  const lastPointer = useRef<string>('mouse')

  const endHold = useCallback(() => {
    const current = hold.current
    hold.current = null
    if (!current) return false
    window.clearTimeout(current.timer)
    if (current.playing) onLive(false)
    return current.playing
  }, [onLive])

  const sample = (event: React.PointerEvent): PointerSample => ({
    id: event.pointerId,
    kind: event.pointerType === 'touch' ? 'touch' : event.pointerType === 'pen' ? 'pen' : 'mouse',
    t: event.timeStamp,
    ...pointFrom(event.clientX, event.clientY),
  })

  const apply = (result: ReturnType<Gestures['move']>) => {
    switch (result.type) {
      case 'view':
        setView(result.view)
        break
      case 'drag':
        setDrag({ x: result.dx, y: result.dy })
        break
      case 'settle':
        setDrag({ x: 0, y: 0 })
        break
      case 'swipe':
        setDrag({ x: 0, y: 0 })
        onSwipe(result.direction)
        break
      case 'double-tap':
        if (zoomable) {
          const g = geometry.current
          setView(toggleZoom(g.view, result.at, g.box, g.stage, g.max))
        }
        break
      case 'tap':
      case 'none':
        break
    }
  }

  const onPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    lastPointer.current = event.pointerType
    if (event.pointerType === 'mouse' && event.button !== 0) return
    // The Live Photo's badge keeps its pointer.
    if ((event.target as HTMLElement).closest('[data-live-badge]')) return
    if (event.pointerType === 'mouse' && geometry.current.view.scale <= 1.01) return
    event.currentTarget.setPointerCapture(event.pointerId)
    apply(gestures.down(sample(event)))
    if (event.pointerType === 'touch' && liveVideo && !hold.current) {
      hold.current = {
        playing: false,
        timer: window.setTimeout(() => {
          if (hold.current && !gestures.moving && geometry.current.view.scale <= 1.01) {
            hold.current.playing = true
            onLive(true)
          }
        }, holdMs),
      }
    }
  }

  const onPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!gestures.isActive()) return
    const result = gestures.move(sample(event))
    if (hold.current && !hold.current.playing && gestures.moving) endHold()
    // While a Live Photo plays under the finger, the photo stays put.
    if (hold.current?.playing && result.type === 'drag') return
    apply(result)
  }

  const onPointerUp = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!gestures.isActive()) return
    const result = gestures.up(sample(event))
    const wasHolding = gestures.isActive() ? false : endHold()
    if (wasHolding) {
      setDrag({ x: 0, y: 0 })
      return
    }
    apply(result)
  }

  const onPointerCancel = (event: React.PointerEvent<HTMLDivElement>) => {
    endHold()
    apply(gestures.cancel({ id: event.pointerId }))
  }

  useEffect(() => () => void endHold(), [endHold])

  // The Live Photo's video follows `livePlaying`.
  useEffect(() => {
    const node = liveRef.current
    if (!node) return
    if (livePlaying) {
      node.currentTime = 0
      node.play().catch(() => onLive(false))
    } else node.pause()
  }, [livePlaying, onLive])

  const transform = `translate(${String(shown.x + drag.x)}px, ${String(shown.y + drag.y)}px) scale(${String(shown.scale)})`
  const dpr = typeof window === 'undefined' ? 1 : window.devicePixelRatio || 1
  const preview = detail?.renditions.preview ?? null
  const [loadedWidth, setLoadedWidth] = useState(0)
  const wanted = preview
    ? pickWidth(
        preview.widths,
        box.width * dpr * (shown.scale > 1.01 ? Math.min(2, shown.scale) : 1),
      )
    : 0
  // Never step down once a larger preview is in.
  const width = Math.max(wanted, loadedWidth)
  const thumb = item.thumb ? `${item.thumb.url}?w=${String(item.thumb.widths.at(-1) ?? 640)}` : null

  return (
    <div
      ref={stageRef}
      className={cn(
        'relative min-h-0 min-w-0 touch-none overflow-hidden select-none [-webkit-touch-callout:none]',
        shown.scale > 1.01 && 'cursor-grab active:cursor-grabbing',
        className,
      )}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerCancel}
      onDoubleClick={(event) => {
        if (!zoomable || lastPointer.current !== 'mouse') return
        const g = geometry.current
        setView(toggleZoom(g.view, pointFrom(event.clientX, event.clientY), g.box, g.stage, g.max))
      }}
      onContextMenu={(event) => {
        if (lastPointer.current === 'touch') event.preventDefault()
      }}
      data-zoom={shown.scale.toFixed(2)}
      data-item={item.id}
    >
      {box.width > 0 ? (
        <div
          data-testid="viewer-photo"
          className={cn(
            'absolute origin-center',
            drag.x === 0 &&
              drag.y === 0 &&
              'transition-transform duration-150 ease-standard motion-reduce:transition-none',
          )}
          style={{
            left: (stage.width - box.width) / 2,
            top: (stage.height - box.height) / 2,
            width: box.width,
            height: box.height,
            transform,
            backgroundColor: item.color,
          }}
        >
          {video ? (
            detail?.renditions.video ? (
              // Videos from iCloud carry no caption tracks to offer.
              // eslint-disable-next-line jsx-a11y-x/media-has-caption
              <video
                ref={onVideo}
                className="absolute inset-0 size-full bg-black object-contain"
                onClick={(event) => togglePlay(event.currentTarget)}
                playsInline
                preload="metadata"
                poster={detail.renditions.poster?.url}
                aria-label={label}
              >
                <source src={detail.renditions.video.url} type={detail.renditions.video.type} />
              </video>
            ) : thumb ? (
              <img
                alt={label}
                src={thumb}
                className="absolute inset-0 size-full object-cover"
                draggable={false}
              />
            ) : null
          ) : (
            <>
              {thumb ? (
                <img
                  alt=""
                  src={thumb}
                  className="absolute inset-0 size-full object-cover"
                  draggable={false}
                />
              ) : null}
              {preview && width > 0 ? (
                <img
                  alt={label}
                  src={`${preview.url}${preview.url.includes('?') ? '&' : '?'}w=${String(width)}`}
                  className="absolute inset-0 size-full object-cover"
                  draggable={false}
                  onLoad={() => setLoadedWidth((old) => Math.max(old, width))}
                />
              ) : thumb ? (
                <span className="sr-only">{label}</span>
              ) : null}
            </>
          )}
          {liveVideo ? (
            // A Live Photo's few seconds of motion have no speech to caption.
            // eslint-disable-next-line jsx-a11y-x/media-has-caption
            <video
              ref={liveRef}
              aria-hidden="true"
              tabIndex={-1}
              muted={liveMuted}
              playsInline
              preload="auto"
              className={cn(
                'pointer-events-none absolute inset-0 size-full object-cover',
                livePlaying ? 'opacity-100' : 'opacity-0',
              )}
              onEnded={() => onLive(false)}
              onTimeUpdate={(event) =>
                setLiveTime({
                  current: event.currentTarget.currentTime,
                  duration: Number.isFinite(event.currentTarget.duration)
                    ? event.currentTarget.duration
                    : 0,
                })
              }
              data-testid="viewer-live-video"
            >
              <source src={liveVideo.url} type={liveVideo.type} />
            </video>
          ) : null}
          {liveVideo && livePlaying ? (
            <>
              <div
                data-live-badge
                className="glass-thin absolute bottom-3 left-3 flex h-9 items-center gap-2 rounded-full pr-1 pl-3 text-[13px] text-white"
              >
                <LivePhotoIcon size={16} />
                <span className="font-semibold">{t('Playing', { context: 'live' })}</span>
                <span className="tabular-nums">
                  {t('{current} / {duration} s', {
                    current: liveTime.current.toFixed(1),
                    duration: liveTime.duration.toFixed(1),
                  })}
                </span>
                <button
                  type="button"
                  aria-label={liveMuted ? t('Turn the sound on') : t('Turn the sound off')}
                  className="inline-grid size-7 place-items-center rounded-full hover:bg-white/15"
                  onClick={() => onLiveMuted(!liveMuted)}
                >
                  {liveMuted ? <MutedIcon size={16} /> : <VolumeIcon size={16} />}
                </button>
              </div>
              <div aria-hidden="true" className="absolute inset-x-0 bottom-0 h-[3px] bg-white/25">
                <div
                  className="h-full bg-white"
                  style={{
                    width: `${liveTime.duration ? (liveTime.current / liveTime.duration) * 100 : 0}%`,
                  }}
                />
              </div>
            </>
          ) : null}
          {boxes.map((shownBox, index) => (
            <div
              key={index}
              aria-hidden="true"
              data-testid="viewer-box"
              className="pointer-events-none absolute rounded-[3px] border-2 border-white shadow-[0_0_0_1px_rgba(0,0,0,0.45)]"
              style={boxStyle(shownBox.box)}
            >
              {shownBox.label ? (
                <span className="absolute bottom-full left-0 mb-1 rounded-[4px] bg-photo-badge px-1.5 py-0.5 text-micro whitespace-nowrap text-white">
                  {shownBox.label}
                </span>
              ) : null}
            </div>
          ))}
        </div>
      ) : null}
    </div>
  )
}
