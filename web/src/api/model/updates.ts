/**
 * About, update checks and upgrading (docs/api/updates.md). None of this is
 * on the server yet: every endpoint here is an addition. The update-check
 * settings themselves are the server's (`updateCheck` in the instance
 * settings, model/system.ts).
 */
import type { Message, UserSummary } from '../types'

import { msg } from '@/i18n/server-messages'

/**
 * How this instance was installed, which decides who can run an upgrade:
 * the QNAP package (`qpkg`), Docker with the Docker socket given to the
 * container (`docker_socket`), or anything else (`manual`: commands on the host).
 */
export type InstallMode = 'qpkg' | 'docker_socket' | 'manual'

/** A release's notes in three groups, as written on GitHub (English). */
export interface ReleaseNotes {
  added: string[]
  fixed: string[]
  /** Things to know before upgrading. */
  notes: string[]
}

/** A release on GitHub. */
export interface Release {
  version: string
  publishedAt: string
  /** A preview (pre-release). */
  prerelease: boolean
  /** One sentence on what is new (the overview card, the version comparison). */
  summary: string
  notes: ReleaseNotes
  /** The release page on GitHub. */
  url: string
}

export type UpgradeStep = 'download' | 'backup' | 'stop' | 'start' | 'verify'

export const upgradeSteps: readonly UpgradeStep[] = [
  'download',
  'backup',
  'stop',
  'start',
  'verify',
]

/** An upgrade: running, or how it ended. */
export interface Upgrade {
  id: string
  from: string
  to: string
  /** Who replaces the container. */
  runner: 'qpkg' | 'docker_socket'
  state: 'running' | 'succeeded' | 'rolled_back'
  /** The current step while running; the last one reached once finished. */
  step: UpgradeStep
  /** When the current (or last) step began. */
  stepStartedAt: string
  startedAt: string
  startedBy: UserSummary | null
  finishedAt: string | null
  download: { doneBytes: number; totalBytes: number; seconds: number | null }
  /** The database copy made before stopping (after the backup step). */
  backup: { fileName: string; sizeBytes: number } | null
  /** Accounts whose sync was paused for the upgrade (continued afterwards). */
  pausedAccounts: { id: string; name: string }[]
  /** When the new version (or, after a rollback, the old one) began to answer. */
  restartedAt: string | null
  /** The target release's "Added" notes, for the result. */
  newFeatures: string[]
  /** Set when the upgrade was rolled back. */
  failure: {
    /** What happened, in one sentence (`upgrade.health_timeout`, …). */
    summary: Message
    /** Why, in plain words, with the next step (`upgrade.out_of_memory`, …). */
    reason: Message
    /** The last lines of the log (English). */
    log: string[]
  } | null
}

/** `GET /updates` (administrators). Everything About and updates and the overview card show. */
export interface UpdateStatus {
  current: {
    version: string
    builtAt: string
    commit: string
    /** This version's release, when the last check found it. */
    release: Release | null
  }
  install: { mode: InstallMode; canUpgrade: boolean }
  /** The source code (the GitHub repository). */
  sourceUrl: string
  lastCheckedAt: string | null
  /** The last check failed (`update.check_failed`). */
  checkError: Message | null
  /** The newest release newer than this one, in the chosen channels; null when up to date. */
  available: Release | null
  /** An administrator chose to skip this version: no reminders for it. */
  skippedVersion: string | null
  /** No reminders until then ("Remind me later"). */
  remindAfter: string | null
  /** Whether to remind now (navigation dot, overview card): available, not skipped, not postponed. */
  remind: boolean
  /** The latest upgrade, running or finished. */
  upgrade: Upgrade | null
}

/** `GET /upgrade`. */
export interface UpgradeView {
  upgrade: Upgrade | null
}

/** `GET /upgrade/log`. */
export interface UpgradeLog {
  lines: string[]
}

/** Messages the server sends about updates and upgrades (codes in docs/api/updates.md). */
export const updateMessages = {
  checkFailed: msg('The last check could not reach GitHub. It is tried again later.'),
  manualOnly: msg(
    'This installation is upgraded on the host. Run the commands shown in About and updates.',
  ),
  inProgress: msg('An upgrade is already running.'),
  versionUnavailable: msg(
    'Version {version} is not available. Check for new versions and try again.',
  ),
  runnerUnreachable: msg(
    'The package that runs upgrades did not answer. Check that it is running in QTS, then try again.',
  ),
  healthTimeout: msg(
    "The new version didn't answer within {seconds} seconds of starting, so the previous version was put back. The website is back, and photos and settings haven't changed.",
  ),
  outOfMemory: msg(
    "The new version ran out of memory while updating the database structure (only about {freeBytes} was free on the NAS). Close apps you don't need on the NAS for now and try again; if it still fails, attach the log when you report the problem.",
  ),
  downloadFailed: msg(
    "The new version couldn't be downloaded. Check the host's internet connection and try again.",
  ),
  unknownFailure: msg(
    'The new version stopped for a reason it did not report. The log has the details.',
  ),
  noticeSucceededTitle: msg('Upgraded to {version}'),
  noticeSucceededBody: msg("Syncing has continued. See what's new in About and updates."),
  noticeRolledBackTitle: msg("The upgrade to {version} didn't finish"),
  noticeRolledBackBody: msg(
    '{from} was put back and nothing changed. See why in About and updates.',
  ),
  auditSkip: msg('{actor} skipped version {version}.'),
  auditUnskip: msg('{actor} asked to be reminded about version {version} again.'),
  auditUpgradeStart: msg('{actor} started an upgrade to {version}.'),
  auditUpgradeDone: msg('The upgrade to {version} finished.'),
  auditUpgradeRolledBack: msg('The upgrade to {version} failed, so {from} was put back.'),
} as const
