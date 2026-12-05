import { describe, expect, it } from 'vitest'

import {
  actorLabel,
  detailValue,
  doerLabel,
  endReasonText,
  entryText,
  entryTone,
  isActingMark,
  listTime,
} from './audit-text'

import type { AuditEntry } from '@/api/types'
import i18n from '@/i18n'

const en = i18n.getFixedT('en')
const zh = i18n.getFixedT('zh-TW')
const names = new Map([
  ['u_ming', 'Ming Wang'],
  ['u_hua', 'Hua Wang'],
])

function entry(partial: Partial<AuditEntry>): AuditEntry {
  return {
    id: 'au_1',
    at: '2026-11-24T01:00:00Z',
    actorUserId: 'u_ming',
    actorTokenId: null,
    actorName: 'ming',
    actingAsUserId: null,
    actingAsName: null,
    action: 'user.create',
    targetType: 'user',
    targetId: 'u_hua',
    accountId: null,
    ip: '192.168.1.23',
    detail: {},
    message: '{actor} added the user {target}.',
    args: { actor: 'ming', target: 'hua' },
    ...partial,
  }
}

describe('an audit entry in words', () => {
  it('fills the server message with display names where the ids are known', () => {
    expect(entryText(en, entry({}), names)).toBe('Ming Wang added the user Hua Wang.')
    const chinese = entryText(zh, entry({}), names)
    expect(chinese).toContain('Ming Wang')
    expect(chinese).toContain('Hua Wang')
    expect(chinese).not.toContain('added')
  })

  it("keeps the server's names for people no longer there", () => {
    expect(
      entryText(en, entry({ targetId: 'u_gone', args: { actor: 'ming', target: 'wei' } }), names),
    ).toBe('Ming Wang added the user wei.')
  })

  it('names the service and API tokens', () => {
    expect(actorLabel(en, { actorUserId: null, actorName: 'system' }, names)).toBe('The service')
    expect(actorLabel(en, { actorUserId: null, actorName: 'token:Scene tags' }, names)).toBe(
      'API token “Scene tags”',
    )
  })

  it('words settings and the actions the server has no sentence for', () => {
    expect(
      entryText(
        en,
        entry({
          action: 'settings.update',
          message: '{actor} changed the setting {setting}.',
          args: { actor: 'ming', setting: 'security' },
        }),
        names,
      ),
    ).toBe('Ming Wang changed the setting sign-in and security.')
    expect(
      entryText(
        en,
        entry({
          action: 'integration.create',
          message: '{actor}: {action}.',
          args: { actor: 'ming', action: 'integration.create' },
        }),
        names,
      ),
    ).toBe('Ming Wang added a webhook.')
    expect(
      entryText(
        en,
        entry({
          action: 'thing.new',
          message: '{actor}: {action}.',
          args: { actor: 'ming', action: 'thing.new' },
        }),
        names,
      ),
    ).toBe('Ming Wang: thing.new.')
  })

  it('marks failures red and changes worth a look amber', () => {
    expect(entryTone('auth.sign_in_failed')).toBe('err')
    expect(entryTone('access.self_grant')).toBe('warn')
    expect(entryTone('auth.sign_in')).toBe('off')
  })

  it('shows details plainly and times by how long ago', () => {
    expect(detailValue(['catalog:read', 'files:read'])).toBe('catalog:read, files:read')
    expect(detailValue(null)).toBe('—')
    const now = new Date(2026, 10, 24, 10, 0)
    expect(listTime(new Date(2026, 10, 24, 8, 15).toISOString(), now)).toMatch(/08:15/)
    expect(listTime(new Date(2026, 10, 20, 21, 15).toISOString(), now)).toMatch(/21:15/)
  })
})

describe('signing in as someone in the audit log', () => {
  it('names the super administrator and the person they were signed in as', () => {
    const acting = entry({ actingAsUserId: 'u_hua', actingAsName: 'hua' })
    expect(doerLabel(en, acting, names)).toBe('Ming Wang (as Hua Wang)')
    expect(doerLabel(zh, acting, names)).toContain('Hua Wang')
    expect(doerLabel(en, entry({}), names)).toBe('Ming Wang')
  })

  it('tells the start and the end from the steps in between', () => {
    expect(isActingMark('auth.impersonation_start')).toBe(true)
    expect(isActingMark('auth.impersonation_end')).toBe(true)
    expect(isActingMark('account.sign_in')).toBe(false)
  })

  it('says why it ended and for how long', () => {
    expect(endReasonText(en, 'idle', 60)).toBe(
      'Ended by itself after 60 minutes without activity; 60 minutes in all',
    )
    expect(endReasonText(en, 'stopped', 1)).toBe('Went back to their own account; 1 minute in all')
    expect(endReasonText(en, 'stopped', null)).toBe('Went back to their own account')
    expect(endReasonText(en, 'something new', 5)).toBeNull()
  })
})
