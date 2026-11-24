import { Select as SelectPrimitive } from 'radix-ui'
import type { ComponentProps, ReactNode } from 'react'

import { menuClass, menuItemClass } from './menu-styles'

import { CheckIcon, ChevronDownIcon } from '@/components/icons/icons'
import { useFieldControl } from '@/components/ui/field'
import { cn } from '@/lib/utils'

export const selectTriggerClass = cn(
  'inline-flex items-center justify-between gap-2 border border-input bg-card text-left text-foreground',
  'h-12 rounded-[10px] pr-2.5 pl-3 text-[16px] font-medium whitespace-nowrap md:h-10 md:rounded-lg md:text-[14px]',
  '[&>svg]:text-muted-foreground',
  'disabled:cursor-not-allowed disabled:opacity-60 aria-invalid:border-st-err-dot',
)

export interface SelectOption {
  value: string
  label: ReactNode
  /** Shown, but cannot be chosen. */
  disabled?: boolean
}

export interface SelectProps extends Omit<ComponentProps<typeof SelectPrimitive.Root>, 'children'> {
  options: readonly SelectOption[]
  placeholder?: ReactNode
  className?: string
  /** Accessible name when there is no <Field> label. */
  'aria-label'?: string
  'aria-labelledby'?: string
}

export function Select({
  options,
  placeholder,
  className,
  'aria-label': ariaLabel,
  'aria-labelledby': ariaLabelledBy,
  ...rest
}: SelectProps) {
  const field = useFieldControl()
  return (
    <SelectPrimitive.Root {...rest}>
      <SelectPrimitive.Trigger
        {...field}
        aria-label={ariaLabel}
        aria-labelledby={ariaLabelledBy}
        className={cn(selectTriggerClass, className)}
      >
        <SelectPrimitive.Value placeholder={placeholder} />
        <SelectPrimitive.Icon asChild>
          <ChevronDownIcon size={16} />
        </SelectPrimitive.Icon>
      </SelectPrimitive.Trigger>
      <SelectPrimitive.Portal>
        <SelectPrimitive.Content
          position="popper"
          sideOffset={6}
          className={cn(
            menuClass,
            'z-50 min-w-(--radix-select-trigger-width) max-h-(--radix-select-content-available-height)',
          )}
        >
          <SelectPrimitive.Viewport className="flex flex-col gap-0.5">
            {options.map((option) => (
              <SelectPrimitive.Item
                key={option.value}
                value={option.value}
                disabled={option.disabled}
                className={cn(menuItemClass, 'pr-8')}
              >
                <SelectPrimitive.ItemText>{option.label}</SelectPrimitive.ItemText>
                <SelectPrimitive.ItemIndicator className="absolute right-2.5 inline-flex text-primary">
                  <CheckIcon size={16} />
                </SelectPrimitive.ItemIndicator>
              </SelectPrimitive.Item>
            ))}
          </SelectPrimitive.Viewport>
        </SelectPrimitive.Content>
      </SelectPrimitive.Portal>
    </SelectPrimitive.Root>
  )
}
