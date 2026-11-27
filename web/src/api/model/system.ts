/**
 * Instance settings, network and HTTPS, backup roots, notification channels
 * (docs/api/system.md). Settings and network follow the server's types
 * (src/api/generated/server.ts); the roots, the channels, the certificate
 * file chooser and the two-step verification summary are additions.
 */
import type * as Server from '../generated/server'
import type { ChannelKind, Message, UserSummary } from '../types'

import { msg } from '@/i18n/server-messages'

/** The server writes every field (serde defaults); read optional ones as present. */
type Written<T> = { [K in keyof T]-?: Exclude<T[K], undefined> }

/** `GET /instance`: what anyone may know about the instance. */
export type InstanceInfo = Written<Server.InstanceInfo>

/** How the service looks for new versions (`updateCheck` in the instance settings). */
export type UpdateCheckSettings = Written<Server.UpdateCheckSettings>

/** `GET /settings` (administrators). */
export type InstanceSettings = Omit<Written<Server.InstanceSettings>, 'updateCheck'> & {
  updateCheck: UpdateCheckSettings
}

/** `PATCH /settings`: missing fields stay; `updateCheck` is replaced whole, so send both. */
export interface InstanceSettingsUpdate {
  name?: string
  defaultLanguage?: string | null
  usersMayLinkAccounts?: boolean
  requireTotp?: boolean
  updateCheck?: UpdateCheckSettings
}

/** The network settings as stored (what the form edits). `PUT` replaces all of them. */
export type NetworkSettings = Written<Server.NetworkSettings>
export type NetworkField = keyof NetworkSettings

export type ListenerView = Server.ListenerView
export type CertificateInfo = Server.CertificateInfo
export type CertificateCheck = Server.CertificateCheck
export type NetworkProblem = Server.NetworkProblem

/** What runs now (stored settings with the environment's overrides). */
export interface EffectiveNetwork {
  http: ListenerView | null
  https: ListenerView | null
  certificate: CertificateInfo | null
  redirectHttpToHttps: boolean
  trustedProxies: string[]
}

/** `GET` and `PUT /settings/network`. */
export interface NetworkView {
  settings: NetworkSettings
  effective: EffectiveNetwork
  /** Fields fixed by environment variables (`httpPort`, …). */
  overriddenByEnvironment: string[]
  problems: NetworkProblem[]
  certificateCheckSeconds: number
  certificateWarningDays: number
  /** Addresses that reach the service now, from the host this page was opened with; HTTPS first. */
  urls: string[]
}

/** Addition: one entry of the certificate file chooser. */
export interface FileEntry {
  name: string
  path: string
  kind: 'folder' | 'file'
  sizeBytes: number | null
  modifiedAt: string | null
}

/**
 * Addition: `GET /settings/network/files?path=` — a folder under `/data` or
 * a mounted certificate folder. Without `path`: those folders themselves.
 */
export interface FileListing {
  /** The folder listed; null for the list of allowed folders. */
  path: string | null
  /** The folder above, while it is still inside an allowed folder. */
  parent: string | null
  /** The folders the chooser may show. */
  roots: string[]
  entries: FileEntry[]
}

/** Addition: an allowed backup root (a folder mounted into the container) and its disk. */
export interface BackupRoot {
  path: string
  totalBytes: number
  freeBytes: number
  /** The iCloud accounts whose backup folder is under this root. */
  accounts: { id: string; name: string; backupFolder: string }[]
}

export interface BackupRootList {
  items: BackupRoot[]
}

export type EmailSecurity = 'starttls' | 'tls' | 'none'

/**
 * What each kind of channel needs. Secrets are write-only: the server says
 * only whether one is set.
 */
export type ChannelSettings =
  | { kind: 'ntfy'; serverUrl: string; topic: string; tokenSet: boolean }
  | {
      kind: 'email'
      host: string
      port: number
      security: EmailSecurity
      username: string | null
      passwordSet: boolean
      from: string
    }
  | { kind: 'telegram'; chatId: string; botTokenSet: boolean }
  | { kind: 'discord'; webhookUrlSet: boolean }
  | { kind: 'webhook'; url: string; secretSet: boolean }

/** A notification channel as administrators set it up. */
export interface ChannelConfig {
  id: string
  kind: ChannelKind
  name: string
  /** Off: nobody gets messages through it, and it is hidden on Me. */
  enabled: boolean
  settings: ChannelSettings
  /** Enabled users who receive it (at their own address or the shared one). */
  recipients: number
  lastDelivery: { at: string; ok: boolean; error: Message | null } | null
}

export interface ChannelConfigList {
  items: ChannelConfig[]
}

/**
 * A message sent (or not) through a channel: `GET
 * /settings/notification-channels/{id}/deliveries`, the latest 100, newest
 * first (administrators).
 */
export interface ChannelDelivery {
  id: string
  /** The notification it carried; null for a test message. */
  notificationId: string | null
  /** Whom it was for; null for a test (or the shared address). */
  userId: string | null
  test: boolean
  status: 'sent' | 'failed'
  /** Why it failed, in technical English (never a secret). */
  error: string | null
  createdAt: string
}

export interface ChannelDeliveryList {
  items: ChannelDelivery[]
}

/**
 * What a channel's form sends. Secret fields: a string sets it, null clears
 * it, absent keeps it.
 */
export type ChannelSettingsInput =
  | { kind: 'ntfy'; serverUrl: string; topic: string; token?: string | null }
  | {
      kind: 'email'
      host: string
      port: number
      security: EmailSecurity
      username: string | null
      password?: string | null
      from: string
    }
  | { kind: 'telegram'; chatId: string; botToken?: string | null }
  | { kind: 'discord'; webhookUrl?: string | null }
  | { kind: 'webhook'; url: string; secret?: string | null }

export interface ChannelInput {
  name: string
  enabled: boolean
  settings: ChannelSettingsInput
}

/** `POST /settings/notification-channels/{id}/test`: a failure is `ok: false` (`channel.test_failed`). */
export interface ChannelTestResult {
  ok: boolean
  error: Message | null
}

/** Addition: `GET /settings/security`, the impact of requiring two-step verification. */
export interface SecuritySummary {
  userCount: number
  /** Enabled users without two-step verification. */
  withoutTotp: UserSummary[]
}

/** Messages the server sends about this area's additions (codes in docs/api/system.md). */
export const systemMessages = {
  filesOutside: msg(
    'Certificates must be under /data or a certificate folder mounted into the container.',
  ),
  rootMissing: msg('There is no folder {path} in the container. Mount it first.'),
  rootPathInvalid: msg(
    'Give the full path inside the container, starting with /, without . or .. parts.',
  ),
  rootNotWritable: msg(
    "The service may not write to {path}. Check the folder's owner and permissions.",
  ),
  rootSystem: msg('{path} is a system folder; backups cannot go there.'),
  rootOverlaps: msg('{path} overlaps {other}, which is already allowed.'),
  rootInUse: msg('{count} iCloud accounts back up under {path}. Move their backup folders first.'),
  rootInUseOne: msg('{count} iCloud account backs up under {path}. Move its backup folder first.'),
  rootLast: msg('At least one backup root must remain.'),
  channelNameRequired: msg('Enter a name.'),
  channelUrlInvalid: msg('Enter a full address starting with https:// or http://.'),
  channelRequired: msg('Fill this in.'),
  channelTestFailed: msg('The test message could not be sent. Check the settings and try again.'),
  channelSendFailed: msg('The test message could not be sent. See the details.'),
  channelTopicInvalid: msg('Use 1 to 64 letters, digits, dashes or underscores.'),
  channelKindUnsupported: msg(
    'This kind of channel is not supported. Choose ntfy, email, Telegram, Discord or a webhook.',
  ),
  channelEmailInvalid: msg('Enter an email address such as name@example.com.'),
  channelChatInvalid: msg(
    'Use a chat ID such as 123456789 or -1001234567890, or a channel such as @family_photos.',
  ),
  valueInvalid: msg('This value is not valid.'),
  auditRootAdd: msg('{actor} allowed backups under {path}.'),
  auditRootRemove: msg('{actor} removed {path} from the backup roots.'),
  auditChannelAdd: msg('{actor} added the notification channel {name}.'),
  auditChannelChange: msg('{actor} changed the notification channel {name}.'),
  auditChannelRemove: msg('{actor} removed the notification channel {name}.'),
} as const
