import { Popover as PopoverPrimitive } from 'radix-ui'

import { cn } from '@/lib/utils'

export const Popover = PopoverPrimitive.Root
export const PopoverTrigger = PopoverPrimitive.Trigger
export const PopoverAnchor = PopoverPrimitive.Anchor
export const PopoverClose = PopoverPrimitive.Close

/**
 * A small window of thick glass opened from a button: outside any glass bar
 * (a blur inside another blur does not take effect), aligned to its button.
 */
export function PopoverContent({
  className,
  align = 'start',
  sideOffset = 10,
  ...props
}: React.ComponentProps<typeof PopoverPrimitive.Content>) {
  return (
    <PopoverPrimitive.Portal>
      <PopoverPrimitive.Content
        align={align}
        sideOffset={sideOffset}
        collisionPadding={16}
        className={cn(
          'glass-thick z-50 flex max-h-[var(--radix-popover-content-available-height)] max-w-[calc(100vw-32px)] flex-col overflow-y-auto rounded-[22px] p-4 text-popover-foreground outline-none',
          className,
        )}
        {...props}
      />
    </PopoverPrimitive.Portal>
  )
}
