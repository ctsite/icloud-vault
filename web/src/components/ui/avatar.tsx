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
      // The initial is drawn by CSS, so it is neither read out nor part of a control's visible label.
      data-initial={initial.toLocaleUpperCase()}
      className={cn(
        'inline-grid shrink-0 place-items-center rounded-full font-semibold text-white before:content-[attr(data-initial)]',
        size === 'sm' && 'size-6 text-[11px]',
        size === 'default' && 'size-8 text-[13px]',
        size === 'lg' && 'size-12 text-[18px]',
        colorClass[colorIndex],
        className,
      )}
      {...props}
    />
  )
}

/**
 * A person's avatar, or a neutral "?" when there is nobody (an iCloud account
 * without an owner).
 */
export function PersonAvatar({
  person,
  className,
  ...props
}: Omit<AvatarProps, 'name' | 'colorIndex'> & {
  person: { displayName: string; avatarColor: AvatarColor } | null
}) {
  return person ? (
    <Avatar
      name={person.displayName}
      colorIndex={person.avatarColor}
      className={className}
      {...props}
    />
  ) : (
    <Avatar
      name="?"
      colorIndex={0}
      className={cn('bg-muted text-muted-foreground', className)}
      {...props}
    />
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
