import { act, renderHook } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import { toggleFullScreen, useVideoState } from './video'

/**
 * A playing video as WebKit (every browser on iPhone) shows it: between
 * two of its events, each read of `currentTime` gives a later time, moved
 * on with the clock.
 */
function playingVideo() {
  const video = document.createElement('video')
  let clock = 10
  let paused = false
  Object.defineProperty(video, 'currentTime', {
    configurable: true,
    get: () => (clock += paused ? 0 : 0.001),
  })
  Object.defineProperty(video, 'paused', { configurable: true, get: () => paused })
  Object.defineProperty(video, 'duration', { configurable: true, get: () => 60 })
  return {
    video,
    jump: (seconds: number) => {
      clock = seconds
    },
    pause: () => {
      paused = true
    },
  }
}

describe('a video state', () => {
  it('settles while a playing video’s time moves between reads', () => {
    const { video } = playingVideo()
    const hook = renderHook(() => useVideoState(video))
    expect(hook.result.current.paused).toBe(false)
    expect(hook.result.current.duration).toBe(60)
    const first = hook.result.current
    hook.rerender()
    expect(hook.result.current).toBe(first)
  })

  it('follows the video’s events', () => {
    const { video, jump, pause } = playingVideo()
    const hook = renderHook(() => useVideoState(video))
    act(() => {
      jump(30)
      video.dispatchEvent(new Event('timeupdate'))
    })
    expect(hook.result.current.current).toBeGreaterThanOrEqual(30)
    expect(hook.result.current.current).toBeLessThan(31)
    act(() => {
      pause()
      video.dispatchEvent(new Event('pause'))
    })
    expect(hook.result.current.paused).toBe(true)
  })

  it('is the resting state without a video', () => {
    const hook = renderHook(() => useVideoState(null))
    expect(hook.result.current).toEqual({
      paused: true,
      current: 0,
      duration: 0,
      muted: false,
      rate: 1,
    })
  })
})

describe('full screen', () => {
  function viewer() {
    const main = document.createElement('main')
    const video = document.createElement('video')
    main.append(video)
    const own = vi.fn()
    Object.defineProperty(video, 'webkitEnterFullscreen', { configurable: true, value: own })
    return { main, video, own }
  }

  it('puts the viewer full screen where the browser can', () => {
    const { main, video, own } = viewer()
    const request = vi.fn(() => Promise.resolve())
    Object.defineProperty(main, 'requestFullscreen', { configurable: true, value: request })
    toggleFullScreen(video)
    expect(request).toHaveBeenCalledOnce()
    expect(own).not.toHaveBeenCalled()
  })

  it('opens the video in its own player on iPhone, which has no full screen for the page', () => {
    const { main, video, own } = viewer()
    expect('requestFullscreen' in main).toBe(false)
    expect(() => toggleFullScreen(video)).not.toThrow()
    expect(own).toHaveBeenCalledOnce()
  })
})
