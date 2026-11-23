/**
 * The link flow's steps and the choices behind its controls: which steps a
 * person goes through, the schedule presets, and the folder suggestions.
 */
import type { LinkFolder, LinkRoot, Schedule } from '@/api/types'

export type LinkStep = 'intro' | 'sign-in' | 'code' | 'owner' | 'folder' | 'options' | 'summary'

/** Six steps for a user linking their own; administrators also choose the owner and viewers. */
export function linkSteps(chooseOwner: boolean): LinkStep[] {
  return chooseOwner
    ? ['intro', 'sign-in', 'code', 'owner', 'folder', 'options', 'summary']
    : ['intro', 'sign-in', 'code', 'folder', 'options', 'summary']
}

/** How often an account syncs by itself. */
export type Frequency = 'hourly' | 'six_hours' | 'daily' | 'weekly'

export const frequencyMinutes: Record<Frequency, number> = {
  hourly: 60,
  six_hours: 360,
  daily: 1440,
  weekly: 10_080,
}

/** When runs may start; `any` has no window. */
export const windowChoices = ['any', '00:00-06:00', '02:00-06:00', '22:00-06:00'] as const
export type WindowChoice = (typeof windowChoices)[number]

export function frequencyOf(schedule: Schedule): Frequency {
  const found = (Object.keys(frequencyMinutes) as Frequency[]).find(
    (key) => frequencyMinutes[key] === schedule.everyMinutes,
  )
  return found ?? 'daily'
}

export function windowOf(schedule: Schedule): WindowChoice {
  const window = schedule.windows[0]
  if (!window) return 'any'
  const key = `${window.start}-${window.end}`
  return (windowChoices as readonly string[]).includes(key) ? (key as WindowChoice) : 'any'
}

export function scheduleFor(frequency: Frequency, window: WindowChoice): Schedule {
  const [start = '', end = ''] = window === 'any' ? [] : window.split('-')
  return {
    enabled: true,
    everyMinutes: frequencyMinutes[frequency],
    cron: null,
    windows: window === 'any' ? [] : [{ start, end }],
  }
}

/** `02:00–06:00`, with an en dash. */
export function windowText(window: Exclude<WindowChoice, 'any'>): string {
  return window.replace('-', '–')
}

/** A folder name the person typed: one path part, not only dots, no slashes. */
export function folderNameProblem(name: string): 'empty' | 'invalid' | null {
  const trimmed = name.trim()
  if (!trimmed) return 'empty'
  if (/[/\\]/.test(trimmed) || trimmed.replace(/[. ]/g, '') === '' || trimmed.length > 100) {
    return 'invalid'
  }
  return null
}

/** `/photos` + `hua` → `/photos/hua`. */
export function joinPath(root: string, name: string): string {
  return `${root.replace(/\/+$/, '')}/${name.trim()}`
}

/** A new folder's name: the owner's user name, or with -2, -3… when that folder exists. */
export function suggestFolderName(base: string, folders: readonly LinkFolder[]): string {
  const clean = base.trim().replace(/[/\\]/g, '-') || 'icloud'
  const taken = new Set(folders.map((f) => f.name))
  if (!taken.has(clean)) return clean
  for (let n = 2; ; n += 1) {
    const candidate = `${clean}-${n}`
    if (!taken.has(candidate)) return candidate
  }
}

/** The root to suggest: the one with the most free space. */
export function suggestRoot(roots: readonly LinkRoot[]): LinkRoot | null {
  return roots.reduce<LinkRoot | null>(
    (best, root) => (!best || root.freeBytes > best.freeBytes ? root : best),
    null,
  )
}

/** The root a backup folder lies in. */
export function rootOf(roots: readonly LinkRoot[], path: string): LinkRoot | null {
  return roots.find((root) => path.startsWith(`${root.path.replace(/\/+$/, '')}/`)) ?? null
}
