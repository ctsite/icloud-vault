import { cva, type VariantProps } from 'class-variance-authority'
import { Slot } from 'radix-ui'
import type { ComponentProps } from 'react'

import { cn } from '@/lib/utils'

/**
 * Buttons: 40 high (sm 32, lg 48). One primary button per screen; a button
 * says what happens when pressed, and a flow keeps the same name throughout.
 * No hover animation: hover only changes the colour.
 */
export const buttonVariants = cva(
  [
    'inline-flex shrink-0 items-center justify-center gap-2 rounded-full border',
    'transition-[background-color,filter] duration-140 ease-[var(--ease-out)]',
    'h-10 px-4 text-[14px] leading-none font-semibold whitespace-nowrap select-none',
    'disabled:cursor-not-allowed disabled:opacity-45 aria-disabled:cursor-not-allowed aria-disabled:opacity-45',
    '[&_svg:not([data-size])]:size-[18px]',
  ],
  {
    variants: {
      variant: {
        primary:
          'border-transparent bg-primary text-primary-foreground hover:not-disabled:bg-primary-hover',
        secondary: 'border-input bg-card text-foreground hover:not-disabled:bg-muted',
        ghost: 'border-transparent bg-transparent text-foreground hover:not-disabled:bg-muted',
        quiet: 'border-transparent bg-muted text-foreground hover:not-disabled:bg-muted-2',
        soft: 'border-transparent bg-muted text-foreground hover:not-disabled:bg-muted-2',
        danger:
          'border-transparent bg-destructive text-destructive-foreground hover:not-disabled:brightness-[0.92]',
        'danger-ghost':
          'border-transparent bg-transparent text-st-err hover:not-disabled:bg-st-err-bg',
        link: 'h-auto rounded-none border-0 bg-transparent px-0 font-medium text-primary underline-offset-[3px] hover:underline',
        /** A control on regular glass (bars, toolbars): the glass is around it. */
        'on-glass':
          'border-transparent bg-transparent text-glass-foreground hover:not-disabled:bg-glass-hover aria-pressed:bg-glass-selected aria-pressed:text-glass-selected-foreground aria-pressed:shadow-e1 aria-expanded:bg-glass-hover',
        /** A lone button that is itself the glass (regular). */
        glass: 'glass hover:not-disabled:glass-hover',
        /** A lone button that is itself thin glass (over photos and in the viewer). */
        'glass-thin':
          'glass-thin hover:not-disabled:thin-hover aria-pressed:bg-white aria-pressed:text-[#161a1b] aria-pressed:bg-none',
      },
      size: {
        // Small buttons grow to the 44 px touch target on phones.
        sm: 'h-8 gap-1.5 px-3 text-[13px] max-md:h-11',
        default: '',
        lg: 'h-12 px-5 text-[16px]',
        icon: 'w-10 px-0',
        'icon-sm': 'h-8 w-8 px-0 max-md:size-11',
        'icon-lg': 'h-12 w-12 px-0',
        /** A 44 × 44 touch target, for phone headers and icon-only actions. */
        touch: 'size-11 px-0',
        /** 44 × 44, the round buttons on glass. */
        'icon-glass': 'size-11 px-0',
      },
      block: { true: 'w-full' },
    },
    defaultVariants: { variant: 'secondary', size: 'default' },
  },
)

export interface ButtonProps extends ComponentProps<'button'>, VariantProps<typeof buttonVariants> {
  /** Renders the child element (a link) with button styles. */
  asChild?: boolean
}

export function Button({
  className,
  variant,
  size,
  block,
  asChild = false,
  type,
  ...props
}: ButtonProps) {
  const classes = cn(buttonVariants({ variant, size, block }), className)
  if (asChild) return <Slot.Root className={classes} {...props} />
  return <button type={type ?? 'button'} className={classes} {...props} />
}
