import {
  createElement,
  useEffect,
  useLayoutEffect,
  useRef,
  type CSSProperties,
  type ReactNode,
  type Ref,
} from 'react'
import { useTranslation } from 'react-i18next'

import { bootFrame, bootSheet, type BootNode, type BootSheetOptions } from '@/app/boot-frame'
import { alignSweeps, placeSweep } from '@/lib/sweep'

/** An HTML attribute's name as a React prop (`class` → `className`, `stroke-width` → `strokeWidth`). */
function propName(name: string): string {
  if (name === 'class') return 'className'
  if (name.startsWith('aria-') || name.startsWith('data-')) return name
  return name.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase())
}

function render(node: BootNode, key?: number, extra?: Record<string, unknown>): ReactNode {
  const props: Record<string, unknown> = { key }
  for (const [name, value] of Object.entries(node.attrs ?? {})) props[propName(name)] = value
  Object.assign(props, extra)
  const children = node.children?.map((child, i) => render(child, i))
  return createElement(node.tag, props, ...(children ?? []))
}

/**
 * The boot frame (src/app/boot-frame.ts) as React elements: the same markup
 * index.html starts with. `under`: a layout's bars are drawn over it while
 * its page comes; only the sheet shows, under them.
 */
export function BootFrame({
  frameRef,
  under,
}: {
  frameRef?: Ref<HTMLDivElement>
  under?: boolean
}) {
  return render(bootFrame, undefined, { ref: frameRef, 'data-under': under ? '' : undefined })
}

/**
 * While the session or the first page's code loads: the boot frame again
 * (nothing changes on screen when React takes over from index.html), its
 * light in step with the one before, and a status for screen readers.
 */
export function BootSplash({ under = false }: { under?: boolean }) {
  const { t } = useTranslation()
  const frame = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => alignSweeps(frame.current), [])
  return (
    <>
      <BootFrame frameRef={frame} under={under} />
      <div role="status" className="sr-only">
        {t('Loading…')}
      </div>
    </>
  )
}

export interface BootSheetProps extends BootSheetOptions {
  /** The grid's row height on desktops (px). */
  row: number
  /** The grid's columns on phones. */
  columns: number
  className?: string
}

/**
 * The boot frame's sheet in a page (the photo grid before its list's shape
 * is known): the same placeholders, at the page's tile size, under the
 * light that swept the boot frame.
 */
export function BootSheet({ month, day, row, columns, className }: BootSheetProps) {
  const sheet = useRef<HTMLDivElement>(null)
  // After the first paint (a new sweep starts off-screen, so nothing shows meanwhile):
  // the page's first frame is not held back by measuring.
  useEffect(() => {
    sheet.current?.querySelectorAll<HTMLElement>('.sweep').forEach(placeSweep)
    alignSweeps(sheet.current)
  }, [])
  const style = { '--boot-row': `${row}px`, '--boot-cols': columns } as CSSProperties
  return (
    <div aria-hidden="true" className={className} style={style}>
      {render(bootSheet({ month, day }), undefined, { ref: sheet })}
    </div>
  )
}
