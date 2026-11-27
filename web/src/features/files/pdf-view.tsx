/**
 * A PDF in the preview: its pages one under another on the dark stage,
 * drawn here (PDF.js, loaded only for PDFs) rather than in the browser's
 * own viewer, which the site's security headers keep out of frames. A
 * floating control says which page is in view, steps between pages and
 * zooms. Pages are drawn as they come near the view.
 */
import type { PDFDocumentProxy } from 'pdfjs-dist'
import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url'
import { useCallback, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { ChevronLeftIcon, ChevronRightIcon, MinusIcon, PlusIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

const zooms = [0.5, 0.75, 1, 1.25, 1.5, 2] as const

async function openDocument(
  url: string,
  signal: AbortSignal,
  started: (task: { destroy: () => Promise<void> }) => void,
): Promise<PDFDocumentProxy> {
  const pdfjs = await import('pdfjs-dist')
  pdfjs.GlobalWorkerOptions.workerSrc = workerUrl
  const response = await fetch(url, { credentials: 'same-origin', signal })
  if (!response.ok) throw new Error(`the PDF answered ${response.status}`)
  const data = new Uint8Array(await response.arrayBuffer())
  // Errors only: the site fails its checks on console warnings, and PDF.js warns about fonts.
  const task = pdfjs.getDocument({ data, verbosity: 0 })
  started(task)
  return task.promise
}

function PdfPage({
  doc,
  number,
  width,
  ratio,
  onVisible,
}: {
  doc: PDFDocumentProxy
  number: number
  /** The page's width on screen, px. */
  width: number
  /** Height over width, from the first page until this one is known. */
  ratio: number
  onVisible: (number: number, visible: boolean) => void
}) {
  const { t } = useTranslation()
  const box = useRef<HTMLDivElement>(null)
  const canvas = useRef<HTMLCanvasElement>(null)
  const [near, setNear] = useState(false)
  const [height, setHeight] = useState(width * ratio)

  useEffect(() => {
    const el = box.current
    if (!el || typeof IntersectionObserver === 'undefined') {
      setNear(true)
      return undefined
    }
    const nearby = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) setNear(true)
      },
      { rootMargin: '800px 0px' },
    )
    const seen = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) onVisible(number, entry.intersectionRatio > 0.4)
      },
      { threshold: [0, 0.4, 0.6] },
    )
    nearby.observe(el)
    seen.observe(el)
    return () => {
      nearby.disconnect()
      seen.disconnect()
    }
  }, [number, onVisible])

  useEffect(() => {
    if (!near || !canvas.current) return undefined
    let cancelled = false
    let task: { cancel: () => void; promise: Promise<void> } | null = null
    void doc.getPage(number).then((page) => {
      if (cancelled || !canvas.current) return
      const base = page.getViewport({ scale: 1 })
      const scale = width / base.width
      const density = Math.min(window.devicePixelRatio || 1, 2)
      const viewport = page.getViewport({ scale: scale * density })
      const el = canvas.current
      el.width = Math.floor(viewport.width)
      el.height = Math.floor(viewport.height)
      setHeight((base.height / base.width) * width)
      task = page.render({ canvas: el, viewport })
      task.promise.catch(() => undefined)
    })
    return () => {
      cancelled = true
      task?.cancel()
    }
  }, [near, doc, number, width])

  return (
    <div
      ref={box}
      data-testid="pdf-page"
      className="relative mx-auto shrink-0 bg-white shadow-e2"
      style={{ width, height }}
    >
      <canvas
        ref={canvas}
        role="img"
        aria-label={t('Page {n}', { n: formatNumber(number) })}
        className="block size-full"
      />
    </div>
  )
}

export default function PdfView({
  url,
  name,
  onFailed,
}: {
  url: string
  /** The file's name, the pages' accessible name. */
  name: string
  onFailed: () => void
}) {
  const { t } = useTranslation()
  const [doc, setDoc] = useState<PDFDocumentProxy | null>(null)
  const [zoom, setZoom] = useState(1)
  const [current, setCurrent] = useState(1)
  const [ratio, setRatio] = useState(1.414)
  const stage = useRef<HTMLDivElement>(null)
  const [stageWidth, setStageWidth] = useState(800)
  const visible = useRef(new Set<number>())

  useEffect(() => {
    const controller = new AbortController()
    let task: { destroy: () => Promise<void> } | null = null
    openDocument(url, controller.signal, (started) => (task = started))
      .then(async (loaded) => {
        const first = await loaded.getPage(1)
        const view = first.getViewport({ scale: 1 })
        setRatio(view.height / view.width)
        setDoc(loaded)
      })
      .catch(() => {
        if (!controller.signal.aborted) onFailed()
      })
    return () => {
      controller.abort()
      void task?.destroy()
    }
  }, [url, onFailed])

  useEffect(() => {
    const el = stage.current
    if (!el) return undefined
    const measure = () => setStageWidth(el.clientWidth)
    measure()
    if (typeof ResizeObserver === 'undefined') return undefined
    const observer = new ResizeObserver(measure)
    observer.observe(el)
    return () => observer.disconnect()
  }, [])

  const onVisible = useCallback((number: number, shown: boolean) => {
    if (shown) visible.current.add(number)
    else visible.current.delete(number)
    const first = Math.min(...visible.current)
    if (Number.isFinite(first)) setCurrent(first)
  }, [])

  const pages = doc?.numPages ?? 0
  const width = Math.max(240, Math.min(stageWidth - 32, 860) * zoom)

  const goTo = (number: number) => {
    const target = stage.current?.querySelectorAll('[data-testid="pdf-page"]')[number - 1]
    target?.scrollIntoView({ block: 'start', behavior: 'smooth' })
  }

  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      <div
        ref={stage}
        role="region"
        aria-label={name}
        // Focusable, so the keyboard scrolls the pages (axe: scrollable-region-focusable).
        // eslint-disable-next-line jsx-a11y-x/no-noninteractive-tabindex
        tabIndex={0}
        className="flex min-h-0 flex-1 flex-col items-center gap-5 overflow-auto px-4 pt-[84px] pb-28 outline-none"
        aria-busy={doc === null}
      >
        {doc
          ? Array.from({ length: pages }, (_, i) => (
              <PdfPage
                key={i + 1}
                doc={doc}
                number={i + 1}
                width={width}
                ratio={ratio}
                onVisible={onVisible}
              />
            ))
          : null}
      </div>
      {doc ? (
        <div
          role="toolbar"
          aria-label={t('Pages')}
          className={cn(
            'glass-thin absolute bottom-6 left-1/2 flex -translate-x-1/2 items-center gap-1 rounded-full p-1 text-on-media',
          )}
        >
          <Button
            variant="glass-thin"
            size="icon-glass"
            aria-label={t('Previous page')}
            disabled={current <= 1}
            onClick={() => goTo(current - 1)}
          >
            <ChevronLeftIcon size={18} />
          </Button>
          <span
            className="px-2 text-sm font-semibold whitespace-nowrap tabular-nums"
            aria-live="polite"
          >
            {t('Page {n} of {total}', { n: formatNumber(current), total: formatNumber(pages) })}
          </span>
          <Button
            variant="glass-thin"
            size="icon-glass"
            aria-label={t('Next page')}
            disabled={current >= pages}
            onClick={() => goTo(current + 1)}
          >
            <ChevronRightIcon size={18} />
          </Button>
          <span aria-hidden="true" className="mx-1 h-6 w-px bg-glass-stroke" />
          <Button
            variant="glass-thin"
            size="icon-glass"
            aria-label={t('Zoom out')}
            disabled={zoom <= zooms[0]}
            onClick={() => setZoom((z) => [...zooms].reverse().find((s) => s < z) ?? z)}
          >
            <MinusIcon size={18} />
          </Button>
          <span className="w-12 text-center text-sm font-semibold tabular-nums">
            {t('{n}%', { n: formatNumber(Math.round(zoom * 100)) })}
          </span>
          <Button
            variant="glass-thin"
            size="icon-glass"
            aria-label={t('Zoom in')}
            disabled={zoom >= (zooms.at(-1) ?? 2)}
            onClick={() => setZoom((z) => zooms.find((s) => s > z) ?? z)}
          >
            <PlusIcon size={18} />
          </Button>
        </div>
      ) : null}
    </div>
  )
}
