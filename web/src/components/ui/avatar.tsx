import type { ComponentProps } from 'react'

import { cn } from '@/lib/utils'

/** Four fixed colours (white text at 5.2:1 or more), assigned per person. */
export type AvatarColor = 0 | 1 | 2 | 3

const colorClass = ['bg-avatar-1', 'bg-avatar-2', 'bg-avatar-3', 'bg-avatar-4'] as const

export interface AvatarProps extends Omit<ComponentProps<'span'>, 'children'> {
  name: string
  colorIndex: AvatarColor
  size?: 'sm' | 'default' | 'lg'
}

/** The first character of the name on the person's colour. */
export function Avatar({ name, colorIndex, size = 'default', className, ...props }: AvatarProps) {
  const initial = Array.from(name.trim())[0] ?? '?'
  return (
    <span
      aria-hidden="true"
      className={cn(
        'inline-grid shrink-0 place-items-center rounded-full font-semibold text-white',
        size === 'sm' && 'size-6 text-[11px]',
        size === 'default' && 'size-8 text-[13px]',
        size === 'lg' && 'size-12 text-[18px]',
        colorClass[colorIndex],
        className,
      )}
      {...props}
    >
      {initial.toLocaleUpperCase()}
    </span>
  )
}

/** Overlapping avatars with a ring in the surface colour. */
export function AvatarStack({ className, ...props }: ComponentProps<'span'>) {
  return (
    <span
      className={cn('inline-flex [&>*]:shadow-[0_0_0_2px_var(--card)] [&>*+*]:-ml-1.5', className)}
      {...props}
    />
  )
}
