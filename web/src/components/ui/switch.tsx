import { Switch as SwitchPrimitive } from 'radix-ui'
import type { ComponentProps } from 'react'

import { cn } from '@/lib/utils'

/** A switch for a boolean setting (lists, multi-select and filters use checkboxes). */
export function Switch({ className, ...props }: ComponentProps<typeof SwitchPrimitive.Root>) {
  return (
    <SwitchPrimitive.Root
      className={cn(
        'relative h-[26px] w-11 shrink-0 rounded-full border-0 bg-muted-2 p-0 shadow-[inset_0_0_0_1px_var(--input)]',
        'data-[state=checked]:bg-primary data-[state=checked]:shadow-none',
        'disabled:cursor-not-allowed disabled:opacity-50',
        className,
      )}
      {...props}
    >
      <SwitchPrimitive.Thumb
        className={cn(
          'absolute top-[3px] left-[3px] block size-5 rounded-full bg-white shadow-[0_1px_3px_rgba(0,0,0,0.25)]',
          'transition-[left] duration-150 ease-[ease] data-[state=checked]:left-[21px]',
        )}
      />
    </SwitchPrimitive.Root>
  )
}
