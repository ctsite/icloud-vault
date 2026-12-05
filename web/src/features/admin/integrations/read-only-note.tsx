import type { ReactNode } from 'react'

import { InfoCircleIcon } from '@/components/icons/icons'

/** Where the controls are that don't show while signed in as someone. */
export function ReadOnlyNote({ children }: { children: ReactNode }) {
  return (
    <p className="flex items-start gap-2 text-cap text-muted-foreground">
      <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
      <span>{children}</span>
    </p>
  )
}
