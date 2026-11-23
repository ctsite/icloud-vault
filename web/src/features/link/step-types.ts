import type { LinkDraft } from './draft'

import type { LinkContext } from '@/api/types'

/** What every step passes to its frame. */
export interface FrameProps {
  title: string
  step: number
  total: number
  onBack?: () => void
  onCancel: () => void
}

/** What every step of the link flow gets. */
export interface StepProps {
  frame: FrameProps
  context: LinkContext
  draft: LinkDraft
  update: (patch: Partial<LinkDraft>) => void
  next: () => void
}

/** The form every step submits with its main button. */
export const stepFormId = 'link-step'
