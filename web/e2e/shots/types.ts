import type { Page } from '@playwright/test'

import type { Scenario } from '../fixtures'

export type Step = (page: Page) => Promise<void>

/** name, path, mock scenario, what to do before the picture. */
export type ShotTuple = [string, string, Scenario, Step?]

export interface ShotList {
  /** A function of the text lookup, so one definition runs in both languages. */
  shots: (tr: import('../fixtures').Translate) => ShotTuple[]
  /** Open panels, menus and dialogs: captured as the screen shows them. */
  overlays?: readonly string[]
  /** Also in English (at 1440 and 390 px). */
  english?: readonly string[]
  /** Main pages: also at 1024 and 768 px. */
  main?: readonly string[]
  /** Screens where a request fails on purpose before any answer (the server out of reach). */
  serverMayGoAway?: readonly string[]
}
