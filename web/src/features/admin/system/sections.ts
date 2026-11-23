import type { TFunction } from 'i18next'

import type { BackupRoot, ChannelKind } from '@/api/types'

/** The sections, in the order of the side list; the URL slugs match notification links. */
export const systemSections = [
  'network',
  'security',
  'storage',
  'notifications',
  'general',
] as const
export type SystemSection = (typeof systemSections)[number]

export function isSection(value: string | undefined): value is SystemSection {
  return (systemSections as readonly string[]).includes(value ?? '')
}

export function sectionLabel(t: TFunction, section: SystemSection): string {
  switch (section) {
    case 'network':
      return t('Network and HTTPS')
    case 'security':
      return t('Sign-in and security')
    case 'storage':
      return t('Allowed backup roots')
    case 'notifications':
      return t('Notification channels')
    case 'general':
      return t('General', { context: 'settings' })
  }
}

/** Below 5% free a disk is low; below 1% it is full for practical purposes. */
export function spaceTone(
  root: Pick<BackupRoot, 'totalBytes' | 'freeBytes'>,
): 'ok' | 'warn' | 'err' {
  if (root.totalBytes <= 0) return 'ok'
  const free = root.freeBytes / root.totalBytes
  if (free < 0.01) return 'err'
  if (free < 0.05) return 'warn'
  return 'ok'
}

export function channelKindLabel(t: TFunction, kind: ChannelKind): string {
  switch (kind) {
    case 'ntfy':
      return 'ntfy'
    case 'email':
      return t('Email')
    case 'telegram':
      return 'Telegram'
    case 'discord':
      return 'Discord'
    case 'webhook':
      return t('Webhook')
  }
}
