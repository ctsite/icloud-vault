/**
 * Thumbnails fading in (the `thumb` class, src/styles/boot.css): from the
 * tile's colour once loaded; at once when this page has shown that
 * thumbnail before or the browser has it in memory as it is put on the
 * page (scrolling back, back from the viewer, entering selection mode).
 * No state per tile: the image's own load event marks it in the DOM.
 */

/** Thumbnails this page has shown (by address). */
const shown = new Set<string>()

export function thumbShown(src: string): boolean {
  return shown.has(src)
}

/** Shows a loaded thumbnail: fading in, or at once (`instant`). */
export function showThumb(image: HTMLImageElement, instant = false): void {
  if (!image.classList.contains('thumb')) return
  image.dataset.shown ??= instant ? 'instant' : ''
  const src = image.getAttribute('src')
  if (!src) return
  if (shown.size > 5000) shown.clear()
  shown.add(src)
}

function onLoad(this: HTMLImageElement): void {
  // While the grid scrolls, thumbnails pass by: no fade (the grid's `data-moving`).
  showThumb(this, this.closest('[data-moving], [data-fast]') !== null)
}

/**
 * The thumbnail's ref: one the browser already has when it is put on the
 * page shows at once; any other fades in when it has loaded.
 */
export function whenComplete(image: HTMLImageElement | null): void {
  if (!image) return
  if (image.complete && image.naturalWidth > 0) showThumb(image, true)
  else image.addEventListener('load', onLoad, { once: true })
}
