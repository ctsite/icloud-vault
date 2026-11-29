/**
 * A person's face from iCloud (their avatar, a face crop a sync fetched),
 * or the first letter of their name until there is one.
 */
import { Avatar, type AvatarColor } from '@/components/ui/avatar'
import { cn } from '@/lib/utils'

const sizes = { sm: 'size-6', default: 'size-8', lg: 'size-12' } as const

function colorOf(id: string): AvatarColor {
  let h = 0
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) >>> 0
  return (h % 4) as AvatarColor
}

export function PersonFace({
  person,
  size = 'default',
  className,
}: {
  person: { id: string; name: string; avatar: string | null }
  size?: keyof typeof sizes
  className?: string
}) {
  if (person.avatar) {
    return (
      <img
        alt=""
        src={person.avatar}
        className={cn('shrink-0 rounded-full bg-muted object-cover', sizes[size], className)}
      />
    )
  }
  return (
    <Avatar name={person.name} colorIndex={colorOf(person.id)} size={size} className={className} />
  )
}
