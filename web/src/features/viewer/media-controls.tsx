/**
 * The viewer's own controls for a video (the web version, H.264): a bar of
 * thin glass above the strip of the day's items (play or pause, the time,
 * the position, the length, sound, speed and full screen; phones: play,
 * time, position and sound) and a large play button while paused. The
 * state and the keys are in video.ts.
 */
import { useTranslation } from 'react-i18next'

import {
  clock,
  seek,
  setSpeed,
  toggleFullScreen,
  toggleMuted,
  togglePlay,
  type VideoState,
} from './video'

import {
  FullScreenIcon,
  MutedIcon,
  PauseIcon,
  PlayIcon,
  VolumeIcon,
} from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'

const speeds = [0.5, 1, 1.5, 2] as const

/** The large play button in the middle of a paused video. */
export function BigPlay({ video, state }: { video: HTMLVideoElement | null; state: VideoState }) {
  const { t } = useTranslation()
  if (!state.paused) return null
  return (
    <Button
      variant="glass-thin"
      aria-label={t('Play the video')}
      className="pointer-events-auto size-[76px] rounded-full px-0 [&_svg]:size-8"
      onClick={() => togglePlay(video)}
    >
      <PlayIcon className="translate-x-0.5" />
    </Button>
  )
}

/** The bar of a video: play, time, position, length, sound, speed and full screen. */
export function VideoBar({
  video,
  state,
  compact = false,
}: {
  video: HTMLVideoElement | null
  state: VideoState
  /** Phones: play, time, position and sound only. */
  compact?: boolean
}) {
  const { t } = useTranslation()
  const nextSpeed =
    speeds[(speeds.indexOf(state.rate as (typeof speeds)[number]) + 1) % speeds.length] ?? 1
  const icon = 'size-10 rounded-full px-0 text-white hover:not-disabled:bg-white/15'
  return (
    <div
      role="group"
      aria-label={t('Video controls')}
      className={cn(
        'glass-thin pointer-events-auto flex h-12 w-full items-center gap-1 rounded-full px-1.5 text-white',
        compact ? 'max-w-[358px]' : 'max-w-[520px]',
      )}
    >
      <Button
        variant="ghost"
        className={icon}
        aria-label={state.paused ? t('Play the video') : t('Pause the video')}
        onClick={() => togglePlay(video)}
      >
        {state.paused ? <PlayIcon size={18} /> : <PauseIcon size={18} />}
      </Button>
      <span className="w-12 shrink-0 text-center text-[13px] font-semibold tabular-nums">
        {clock(state.current)}
      </span>
      <input
        type="range"
        className="video-range h-6 min-w-0 flex-1"
        min={0}
        max={state.duration || 0}
        step="any"
        value={Math.min(state.current, state.duration || 0)}
        aria-label={t('Position in the video')}
        aria-valuetext={t('{current} of {duration}', {
          current: clock(state.current),
          duration: clock(state.duration),
        })}
        style={{
          ['--fill' as string]: `${state.duration ? (state.current / state.duration) * 100 : 0}%`,
        }}
        onChange={(event) => {
          seek(video, Number(event.target.value))
        }}
        onKeyDown={(event) => {
          // Five seconds a press, whatever the length.
          if (!video || (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight')) return
          event.preventDefault()
          seek(video, state.current + (event.key === 'ArrowRight' ? 5 : -5))
        }}
      />
      <span className="w-12 shrink-0 text-center text-[13px] text-white/75 tabular-nums">
        {clock(state.duration)}
      </span>
      <Button
        variant="ghost"
        className={icon}
        aria-label={state.muted ? t('Turn the sound on') : t('Turn the sound off')}
        onClick={() => toggleMuted(video)}
      >
        {state.muted ? <MutedIcon size={18} /> : <VolumeIcon size={18} />}
      </Button>
      {compact ? null : (
        <>
          <Button
            variant="ghost"
            className={cn(icon, 'w-12 text-[13px] font-semibold tabular-nums')}
            aria-label={t('Speed {speed}, change to {next}', {
              speed: `${String(state.rate)}×`,
              next: `${String(nextSpeed)}×`,
            })}
            onClick={() => setSpeed(video, nextSpeed)}
          >
            {`${String(state.rate)}×`}
          </Button>
          <Button
            variant="ghost"
            className={icon}
            aria-label={t('Full screen')}
            onClick={() => toggleFullScreen(video)}
          >
            <FullScreenIcon size={18} />
          </Button>
        </>
      )}
    </div>
  )
}
