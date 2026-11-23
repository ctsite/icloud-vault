import { useRef, type ClipboardEvent, type KeyboardEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { cn } from '@/lib/utils'

export interface OtpInputProps {
  value: string
  onChange: (value: string) => void
  /** Called once all digits are filled. */
  onComplete?: (value: string) => void
  length?: number
  invalid?: boolean
  disabled?: boolean
  /** Focus the first box when the input appears. */
  focusOnMount?: boolean
  /** Id of the element that labels the group (a legend or a label). */
  labelledBy?: string
  describedBy?: string
  className?: string
}

/**
 * Six boxes, 56 high. Typing moves to the next box, Backspace to the previous
 * one, and pasting a whole code fills every box.
 */
export function OtpInput({
  value,
  onChange,
  onComplete,
  length = 6,
  invalid = false,
  disabled = false,
  focusOnMount = false,
  labelledBy,
  describedBy,
  className,
}: OtpInputProps) {
  const { t } = useTranslation()
  const refs = useRef<(HTMLInputElement | null)[]>([])
  const digits = Array.from({ length }, (_, i) => value[i] ?? '')

  function focus(index: number) {
    const target = refs.current[Math.max(0, Math.min(length - 1, index))]
    target?.focus()
    target?.select()
  }

  function commit(next: string) {
    const clean = next.replace(/\D/g, '').slice(0, length)
    onChange(clean)
    if (clean.length === length) onComplete?.(clean)
  }

  function handleInput(index: number, raw: string) {
    const typed = raw.replace(/\D/g, '')
    if (!typed) return
    if (typed.length > 1) {
      // Autofill or a paste that skipped onPaste: fill from this box on.
      commit(value.slice(0, index) + typed)
      focus(index + typed.length)
      return
    }
    const chars = digits.slice()
    chars[index] = typed
    commit(chars.join('').slice(0, length))
    focus(index + 1)
  }

  function handleKeyDown(index: number, event: KeyboardEvent<HTMLInputElement>) {
    if (event.key === 'Backspace') {
      event.preventDefault()
      const chars = digits.slice()
      if (chars[index]) {
        chars[index] = ''
        onChange(chars.join('').trimEnd())
      } else if (index > 0) {
        chars[index - 1] = ''
        onChange(chars.join('').trimEnd())
        focus(index - 1)
      }
    } else if (event.key === 'ArrowLeft') {
      event.preventDefault()
      focus(index - 1)
    } else if (event.key === 'ArrowRight') {
      event.preventDefault()
      focus(index + 1)
    }
  }

  function handlePaste(event: ClipboardEvent<HTMLInputElement>) {
    const pasted = event.clipboardData.getData('text').replace(/\D/g, '')
    if (!pasted) return
    event.preventDefault()
    commit(pasted)
    focus(pasted.length)
  }

  return (
    <div
      role="group"
      aria-labelledby={labelledBy}
      aria-describedby={describedBy}
      className={cn('grid grid-cols-6 gap-2', className)}
    >
      {digits.map((digit, index) => (
        <input
          // The boxes are positional; their order never changes.
          key={index}
          ref={(el) => {
            refs.current[index] = el
          }}
          value={digit}
          onChange={(event) => handleInput(index, event.target.value)}
          onKeyDown={(event) => handleKeyDown(index, event)}
          onPaste={handlePaste}
          onFocus={(event) => event.target.select()}
          inputMode="numeric"
          pattern="[0-9]*"
          autoComplete={index === 0 ? 'one-time-code' : 'off'}
          maxLength={length}
          disabled={disabled}
          // Focus lands on the first box when the step opens.
          autoFocus={focusOnMount && index === 0}
          aria-label={t('common.digit', { n: index + 1 })}
          aria-invalid={invalid || undefined}
          className={cn(
            'h-14 w-full min-w-0 rounded-[10px] border border-input bg-card p-0 text-center',
            'text-[24px] font-semibold tabular-nums text-foreground',
            'focus:border-primary focus:shadow-[0_0_0_3px_var(--primary-soft)] focus:outline-none focus-visible:outline-none',
            'aria-invalid:border-st-err-dot aria-invalid:shadow-[0_0_0_3px_var(--st-err-bg)]',
          )}
        />
      ))}
    </div>
  )
}
