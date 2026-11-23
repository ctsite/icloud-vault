import { useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'

/** The five steps; the fifth is the run itself. */
export type Step = 0 | 1 | 2 | 3 | 4

export function useStepLabels(): { label: string }[] {
  const { t } = useTranslation()
  return [
    { label: t('Choose photos') },
    { label: t('See what will happen') },
    { label: t('Type the number') },
    { label: t('Enter your password') },
    { label: t('Run', { context: 'step' }) },
  ]
}

/**
 * After a step or phase changes in place (the route stays), moves focus to
 * the new heading, as a page load would. The first render keeps the
 * browser's focus.
 */
export function useHeadingFocus(key: string): void {
  const first = useRef(true)
  useEffect(() => {
    if (first.current) {
      first.current = false
      return
    }
    const frame = requestAnimationFrame(() => {
      const heading = document.getElementById('main')?.querySelector<HTMLElement>('h1')
      if (!heading) return
      heading.setAttribute('tabindex', '-1')
      heading.focus({ preventScroll: true })
      window.scrollTo({ top: 0 })
    })
    return () => cancelAnimationFrame(frame)
  }, [key])
}
