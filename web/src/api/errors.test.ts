import { describe, expect, it } from 'vitest'

import { ApiError, errorMessage, fieldMessage, serverText } from './errors'
import type { MessageArgs } from './types'

import i18n from '@/i18n'
import { errorMessages, notificationMessages } from '@/i18n/server-messages'

const en = i18n.getFixedT('en')
const zh = i18n.getFixedT('zh-TW')

describe('serverText', () => {
  it('fills arguments whose names are also translation options', () => {
    const message = 'In {context}, {count} of {defaultValue} for {lng} in {ns}.'
    const args = { context: 'step', count: 2, defaultValue: 'x', lng: 'zh-TW', ns: 'other' }
    expect(serverText(en, message, args)).toBe('In step, 2 of x for zh-TW in other.')
    expect(serverText(zh, message, args)).toBe('In step, 2 of x for zh-TW in other.')
  })

  it('does not pull in other entries named in the text', () => {
    expect(serverText(zh, 'Nested $t(Sign in) stays as it is.')).toBe(
      'Nested $t(Sign in) stays as it is.',
    )
  })

  it('translates a known message and formats its arguments', () => {
    const message = errorMessages['password.too_short']
    expect(serverText(en, message, { min: 12 })).toBe('Use at least 12 characters.')
    expect(serverText(zh, message, { min: 12 })).toBe(
      zh('Use at least {min} characters.', { min: 12 }),
    )
    expect(serverText(zh, message, { min: 12 })).not.toBe('Use at least 12 characters.')
  })

  it('shows a message the website does not know in English', () => {
    expect(serverText(zh, 'A new kind of problem with {thing}.', { thing: 'the disk' })).toBe(
      'A new kind of problem with the disk.',
    )
  })
})

describe('every message the website knows from the server', () => {
  const sample = (text: string): MessageArgs =>
    Object.fromEntries([...text.matchAll(/\{(\w+)\}/g)].map((match) => [match[1] ?? '', 2]))
  const messages = [
    ...Object.values(errorMessages),
    ...Object.values(notificationMessages).flatMap((message) => [message.title, message.body]),
  ]

  it('is translated by its bare English text, with its arguments filled', () => {
    const untranslated = messages.filter(
      (message) =>
        serverText(zh, message, sample(message)) === serverText(en, message, sample(message)),
    )
    expect(untranslated).toEqual([])
    const unfilled = messages.filter((message) =>
      /\{\w+\}/.test(serverText(zh, message, sample(message))),
    )
    expect(unfilled).toEqual([])
  })
})

describe('errorMessage and fieldMessage', () => {
  it("prefer the server's message, and word the rest by what happened", () => {
    const error = new ApiError({
      status: 422,
      code: 'validation.failed',
      message: 'Some fields need fixing.',
      fields: {
        password: {
          code: 'password.too_short',
          message: 'Use at least {min} characters.',
          args: { min: 12 },
        },
      },
    })
    expect(errorMessage(en, error)).toBe('Some fields need fixing.')
    expect(fieldMessage(en, error, 'password')).toBe('Use at least 12 characters.')
    expect(fieldMessage(en, error, 'username')).toBeUndefined()
    expect(errorMessage(en, new ApiError({ status: 0, code: 'network.unreachable' }))).toBe(
      "Can't reach Vault for iCloud. Check the network connection and try again.",
    )
    expect(errorMessage(en, new ApiError({ status: 502, code: 'http.502' }))).toMatch(
      /^The server ran into an error/,
    )
  })
})
