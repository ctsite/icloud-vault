/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

import { render, screen } from '@testing-library/react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'

import { BootFrame, BootSheet, BootSplash } from './boot-frame'

import { bootFrame, bootFrameHtml, bootSheet, bootTileCount } from '@/app/boot-frame'

describe('the boot frame', () => {
  it('is the same markup in index.html and in React', () => {
    // index.html gets bootFrameHtml() at build time; BootSplash renders BootFrame.
    expect(renderToStaticMarkup(<BootFrame />)).toBe(bootFrameHtml())
  })

  it('has its place in index.html’s #root', () => {
    const html = readFileSync(join(process.cwd(), 'index.html'), 'utf8')
    expect(html).toContain('<div id="root"><!--boot-frame--></div>')
  })

  it('has no words, no style attributes, and is hidden from assistive technology', () => {
    const html = bootFrameHtml()
    expect(html.replace(/<[^>]*>/g, '')).toBe('')
    expect(html).not.toMatch(/\sstyle=/)
    expect(bootFrame.attrs?.['aria-hidden']).toBe('true')
  })

  it('has every picture: the bars, the sheet and the plain mark', () => {
    const html = bootFrameHtml()
    for (const part of ['boot-top', 'boot-corner', 'boot-dock', 'boot-sheet', 'boot-logo']) {
      expect(html).toContain(part)
    }
    expect(html.match(/<span><\/span>/g)).toHaveLength(bootTileCount)
  })

  it('leaves out the headings a list does not have', () => {
    const album = bootFrameHtml(bootSheet({ month: false, day: false }))
    expect(album).not.toContain('boot-month')
    expect(album).not.toContain('boot-day')
    const days = bootFrameHtml(bootSheet({ month: false, day: true }))
    expect(days).not.toContain('boot-month')
    expect(days).toContain('boot-day')
  })

  it('says it is loading to screen readers, beside the frame', () => {
    const { container } = render(<BootSplash />)
    expect(screen.getByRole('status')).toHaveTextContent('Loading…')
    expect(container.querySelector('.boot')).toHaveAttribute('aria-hidden', 'true')
  })

  it('gives a page’s sheet the grid’s size', () => {
    const { container } = render(<BootSheet month day row={240} columns={3} />)
    const wrapper = container.firstElementChild as HTMLElement
    expect(wrapper.style.getPropertyValue('--boot-row')).toBe('240px')
    expect(wrapper.style.getPropertyValue('--boot-cols')).toBe('3')
    expect(container.querySelectorAll('.sweep')).toHaveLength(3)
  })
})
