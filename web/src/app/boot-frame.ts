/**
 * The boot frame: what the page shows from its first paint, before any of
 * the website's code has run, until the page itself is drawn. It has no
 * words (the translations are not loaded yet) and is hidden from assistive
 * technology; the stylesheet draws it (src/styles/boot.css) with the real
 * tokens, and `/theme-init.js` picks its picture for the address
 * (boot-variant.ts) by attributes on <html>.
 *
 * It is one description, drawn twice: as HTML into index.html when the site
 * is built (`bootFrameHtml`, by a Vite plugin), and as React elements while
 * the session or the first page's code loads (BootSplash), so the change
 * from one to the other cannot be seen. The photo grid draws the same sheet
 * of placeholders (`bootSheet`) until its list's shape is known.
 *
 * Plain data on purpose: Vite's configuration imports this file, outside
 * the app's build.
 */

export interface BootNode {
  tag: string
  /** Attributes as written in HTML (`class`, `stroke-width`). */
  attrs?: Readonly<Record<string, string>>
  children?: readonly BootNode[]
}

function node(tag: string, className: string, children?: readonly BootNode[]): BootNode {
  return children
    ? { tag, attrs: { class: className }, children }
    : { tag, attrs: { class: className } }
}

/** The product mark (as ProductMark draws it), coloured by the stylesheet. */
function mark(className: string): BootNode {
  return {
    tag: 'svg',
    attrs: { class: className, viewBox: '0 0 32 32' },
    children: [
      { tag: 'rect', attrs: { class: 'boot-mark-bg', width: '32', height: '32', rx: '9' } },
      {
        tag: 'circle',
        attrs: {
          class: 'boot-mark-line',
          cx: '16',
          cy: '16',
          r: '8.5',
          fill: 'none',
          'stroke-width': '2.2',
        },
      },
      {
        tag: 'path',
        attrs: {
          class: 'boot-mark-line',
          d: 'M16,7.5v4.2',
          'stroke-width': '2.2',
          'stroke-linecap': 'round',
        },
      },
      { tag: 'circle', attrs: { class: 'boot-mark-dot', cx: '16', cy: '16', r: '2.6' } },
    ],
  }
}

/** Enough tiles to fill a large screen at the smallest size; the sheet hides the rest. */
export const bootTileCount = 180

export interface BootSheetOptions {
  /** A month's large heading above the first day (the timeline). */
  month: boolean
  /** A day's heading above the photos (dated lists). */
  day: boolean
}

/**
 * The sheet of placeholders: a month's heading, a day's line, then rows of
 * photos at the grid's row height (or the phone's square cells). The light
 * sweeps across each part (`sweep`), never across the background between.
 */
export function bootSheet({ month, day }: BootSheetOptions): BootNode {
  const tiles = Array.from({ length: bootTileCount }, (): BootNode => ({ tag: 'span' }))
  return node('div', 'boot-sheet', [
    ...(month ? [node('div', 'boot-month-row', [node('span', 'boot-bar boot-month sweep')])] : []),
    ...(day ? [node('div', 'boot-day-row', [node('span', 'boot-bar boot-day sweep')])] : []),
    node('div', 'boot-tiles sweep', tiles),
  ])
}

/**
 * Every picture at once; the stylesheet shows the one `<html data-boot>`
 * names, at the phone's or the desktop's layout: the floating top bar (or
 * the phone's corner and tab bar) as empty glass in their real places, the
 * sheet, and the faint mark of the plain picture.
 */
export const bootFrame: BootNode = {
  tag: 'div',
  attrs: { class: 'boot', 'aria-hidden': 'true' },
  children: [
    // First, so the bars float over it as they will over the photos.
    bootSheet({ month: true, day: true }),
    node('div', 'boot-top', [
      node('div', 'boot-slot', [node('div', 'boot-cap boot-nav', [mark('boot-mark')])]),
      node('div', 'boot-cap boot-search'),
      node('div', 'boot-slot boot-slot-end', [node('div', 'boot-cap boot-end')]),
    ]),
    node('div', 'boot-cap boot-corner'),
    node('div', 'boot-dock', [
      node('div', 'boot-cap boot-tabs'),
      node('div', 'boot-cap boot-round'),
    ]),
    mark('boot-logo'),
  ],
}

function escape(value: string): string {
  return value.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;')
}

/** The frame as HTML, for index.html. */
export function bootFrameHtml(root: BootNode = bootFrame): string {
  const attrs = Object.entries(root.attrs ?? {})
    .map(([name, value]) => ` ${name}="${escape(value)}"`)
    .join('')
  const inner = (root.children ?? []).map((child) => bootFrameHtml(child)).join('')
  return `<${root.tag}${attrs}>${inner}</${root.tag}>`
}
