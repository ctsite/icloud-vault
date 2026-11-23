import type { ComponentProps } from 'react'

import { useFieldControl } from './field'

import { cn } from '@/lib/utils'

export const inputClass = cn(
  'w-full min-w-0 border border-input bg-card text-foreground',
  // Phones: 48 high and 16 px, so iOS does not zoom in on focus. Larger screens: 40 and 15 px.
  'h-12 rounded-[10px] px-3.5 text-[16px] md:h-10 md:rounded-lg md:px-3 md:text-[15px]',
  'aria-invalid:border-st-err-dot aria-invalid:shadow-[0_0_0_3px_var(--st-err-bg)]',
  'disabled:cursor-not-allowed disabled:opacity-60',
)

export const inputLargeClass =
  'h-12 rounded-[10px] px-3.5 text-[16px] md:h-12 md:rounded-[10px] md:px-3.5 md:text-[16px]'

export interface InputProps extends Omit<ComponentProps<'input'>, 'size'> {
  /** Large (48) at every width: sign-in and step forms. */
  size?: 'default' | 'lg'
}

export function Input({ className, size = 'default', ...props }: InputProps) {
  const field = useFieldControl()
  return (
    <input
      {...field}
      {...props}
      className={cn(inputClass, size === 'lg' && inputLargeClass, className)}
    />
  )
}
