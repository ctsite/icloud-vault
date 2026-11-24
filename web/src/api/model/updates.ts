/**
 * About, update checks and upgrading (docs/api/updates.md), as the server
 * implements them. The update-check settings are in the instance settings
 * (`updateCheck`, model/system.ts).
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
  /** `seconds`: how long the download took (a decimal), once done. */
  download: { doneBytes: number; totalBytes: number; seconds: number | null }
  /** The database copy made before stopping (after the backup step). */
  backup: { fileName: string; sizeBytes: number } | null
  /** Accounts whose sync was paused for the upgrade (continued afterwards). */
  pausedAccounts: { id: string; name: string }[]
  /**
   * When the new version (or, after a rollback, the old one) began to answer.
   * Null for an upgrade that ended before the service was stopped
   * (`upgrade.not_started`): nothing was restarted.
   */
  restartedAt: string | null
  /** The target release's "Added" notes, for the result. */
  newFeatures: string[]
  /** Set when the upgrade was rolled back. */
  failure: {
    /** What happened, in one sentence (`upgrade.health_timeout`, `upgrade.not_started`, …). */
    summary: Message
    /** Why, in plain words, with the next step (`upgrade.out_of_memory`, …). */
    reason: Message
    /** The last lines of the log (English, each starting with an RFC 3339 time in UTC). */
    log: string[]
  } | null
}

/** `GET /updates` (administrators). Everything About and updates and the overview card show. */
export interface UpdateStatus {
  current: {
    version: string
    /** Null when unknown (a development build). */
    builtAt: string | null
    commit: string
    /** This version's release, when the last check found it. */
    release: Release | null
  }
  install: {
    mode: InstallMode
    canUpgrade: boolean
    /**
     * Why the website cannot upgrade although it looked possible (the
     * Docker socket is mounted but unusable…): `install.socket_unusable`,
     * `install.container_unknown`, `install.data_not_mounted` (with `manual`).
     */
    problem: Message | null
    /** `manual`: the commands that upgrade it on the host, one per line. */
    commands: string[]
  }
  /** The source code (the GitHub repository). */
  sourceUrl: string
  lastCheckedAt: string | null
  /** The last check failed (`update.check_failed`). */
  checkError: Message | null
  /** The newest release newer than this one, in the chosen channels; null when up to date. */
  available: Release | null
  /** The oldest QNAP package that can install `available`, when its notes say. */
  availableRequiresPackage: string | null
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
  noImage: msg(
    'Version {version} names no image that can be installed from here. Upgrade on the host instead.',
  ),
  packageTooOld: msg(
    'Version {version} needs version {required} or later of the QNAP package. Upgrade the package in QTS first.',
  ),
  notStarted: msg('The upgrade stopped before the service was restarted, so nothing changed.'),
  newVersionStopped: msg(
    "The new version stopped soon after it started, so the previous version was put back. The website is back, and photos and settings haven't changed.",
  ),
  interrupted: msg(
    "The upgrade was interrupted, so the previous version was put back. The website is back, and photos and settings haven't changed.",
  ),
  exited: msg('The new version stopped with exit code {exitCode}. The log has the details.'),
  backupFailed: msg(
    "The database couldn't be copied before the upgrade (about {freeBytes} is free in the data folder). Free up space there and try again.",
  ),
  runnerFailed: msg(
    'The helper that replaces the container stopped before it finished. The log has the details.',
  ),
  socketUnusable: msg(
    "The Docker socket is mounted, but the service can't use it. Check that the container may read and write it.",
  ),
  containerUnknown: msg(
    "The service can't find its own container through the Docker socket, so it can't upgrade itself.",
  ),
  dataNotMounted: msg(
    'The data folder {path} is not a mounted folder or volume, so a new container would start without it. Mount it, then upgrade.',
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
