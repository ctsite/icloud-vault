import { createContext, useContext, useId, type ComponentProps, type ReactNode } from 'react'

import { AlertCircleIcon } from '@/components/icons/icons'
import { cn } from '@/lib/utils'

interface FieldContextValue {
  id: string
  hintId: string
  errorId: string
  hasHint: boolean
  hasError: boolean
}

const FieldContext = createContext<FieldContextValue | null>(null)

/** The ids and ARIA wiring a control inside a <Field> should use. */
export function useFieldControl(): {
  id?: string
  'aria-describedby'?: string
  'aria-invalid'?: true
} {
  const field = useContext(FieldContext)
  if (!field) return {}
  const describedBy = [field.hasError && field.errorId, field.hasHint && field.hintId]
    .filter(Boolean)
    .join(' ')
  return {
    id: field.id,
    ...(describedBy ? { 'aria-describedby': describedBy } : {}),
    ...(field.hasError ? { 'aria-invalid': true as const } : {}),
  }
}

export interface FieldProps extends Omit<ComponentProps<'div'>, 'children'> {
  label: ReactNode
  /** Help under the control; always visible. */
  hint?: ReactNode
  /** What went wrong and what to do; replaces nothing, shown above the hint. */
  error?: ReactNode
  /** Extra content between the control and the hint (a strength meter). */
  after?: ReactNode
  id?: string
  children: ReactNode
  /** Visually hides the label (it stays the accessible name). */
  hideLabel?: boolean
}

/** Label on top, help below; on error the border turns red and the reason shows below. */
export function Field({
  label,
  hint,
  error,
  after,
  id,
  children,
  className,
  hideLabel,
  ...rest
}: FieldProps) {
  const generated = useId()
  const controlId = id ?? `f${generated}`
  const value: FieldContextValue = {
    id: controlId,
    hintId: `${controlId}-hint`,
    errorId: `${controlId}-error`,
    hasHint: !!hint,
    hasError: !!error,
  }
  return (
    <FieldContext.Provider value={value}>
      <div className={cn('flex min-w-0 flex-col gap-1.5', className)} {...rest}>
        <label htmlFor={controlId} className={cn(labelClass, hideLabel && 'sr-only')}>
          {label}
        </label>
        {children}
        {after}
        {error ? (
          <p id={value.errorId} className={errorClass}>
            <AlertCircleIcon size={16} className="mt-0.5" />
            <span>{error}</span>
          </p>
        ) : null}
        {hint ? (
          <p id={value.hintId} className={hintClass}>
            {hint}
          </p>
        ) : null}
      </div>
    </FieldContext.Provider>
  )
}

export const labelClass = 'text-[14px] leading-5 font-semibold text-foreground'
export const hintClass = 'text-[13px] leading-5 text-muted-foreground'
export const errorClass = 'flex items-start gap-1.5 text-[13px] leading-5 text-st-err'
