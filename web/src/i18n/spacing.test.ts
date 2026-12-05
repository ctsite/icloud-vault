import { describe, expect, it } from 'vitest'

import i18n from './index'
import { joinNames } from './labels'
import catalog from './locales/zh-TW.json'
import { fillPlaceholders, markValue, resolveValueMarks, valueEnd, valueStart } from './spacing'

// Chinese test text comes from the translation file (the only place it may be written).
const chineseName = catalog['@language'] // a Chinese word
const zh = i18n.getFixedT('zh-TW')
const en = i18n.getFixedT('en')
const han = chineseName.slice(0, 1)
const comma = '\uFF0C' // full-width comma

describe('spacing around filled-in values', () => {
  it('puts a space between Chinese text and a Latin name or a number', () => {
    expect(fillPlaceholders(`${han}{name}${han}`, { name: 'Ming Wang' }, 'zh-TW')).toBe(
      `${han} Ming Wang ${han}`,
    )
    expect(fillPlaceholders(`{count}${han}`, { count: 12 }, 'zh-TW')).toBe(`12 ${han}`)
  })

  it('puts none around a Chinese value, beside punctuation, or at either end', () => {
    expect(fillPlaceholders(`${han}{name}${han}`, { name: chineseName }, 'zh-TW')).toBe(
      `${han}${chineseName}${han}`,
    )
    expect(fillPlaceholders(`{name}${comma}{other}`, { name: 'Ming', other: 'Hua' }, 'zh-TW')).toBe(
      `Ming${comma}Hua`,
    )
    expect(fillPlaceholders('{name}', { name: 'Ming' }, 'zh-TW')).toBe('Ming')
  })

  it('puts a space between a Chinese value and Latin text, and never doubles one', () => {
    expect(fillPlaceholders('iCloud{name}', { name: chineseName }, 'zh-TW')).toBe(
      `iCloud ${chineseName}`,
    )
    expect(fillPlaceholders(`${han} {name}`, { name: 'Ming' }, 'zh-TW')).toBe(`${han} Ming`)
  })

  it('looks past an element around the value, and puts the space outside it', () => {
    expect(fillPlaceholders(`${han}<b>{name}</b>${han}`, { name: 'Ming Wang' }, 'zh-TW')).toBe(
      `${han} <b>Ming Wang</b> ${han}`,
    )
    expect(fillPlaceholders(`${han}<b>{name}</b>${han}`, { name: chineseName }, 'zh-TW')).toBe(
      `${han}<b>${chineseName}</b>${han}`,
    )
    expect(fillPlaceholders(`${han} <0>{path}</0> ${han}`, { path: '/icloud/ming' }, 'zh-TW')).toBe(
      `${han} <0>/icloud/ming</0> ${han}`,
    )
    expect(fillPlaceholders(`<big>{used}</big>${han}`, { used: '1.2 TB' }, 'zh-TW')).toBe(
      `<big>1.2 TB</big> ${han}`,
    )
  })

  it('leaves English alone and removes every mark', () => {
    expect(fillPlaceholders('Hello {name}.', { name: chineseName }, 'en')).toBe(
      `Hello ${chineseName}.`,
    )
    expect(resolveValueMarks(markValue('x'), false)).toBe('x')
    expect(resolveValueMarks(`a${markValue('')}b`, true)).toBe('ab')
  })

  it('applies to t, plurals, server arguments and lists, in the translation file too', () => {
    const viewers = zh(
      'The super administrator, {name}, can sign in as you and then sees it too; each time is written to the audit log.',
      {
        name: 'Ming Wang',
      },
    )
    expect(viewers).toContain(' Ming Wang ')
    expect(viewers).not.toMatch(new RegExp(`[${valueStart}${valueEnd}]`))
    const chinese = zh(
      'The super administrator, {name}, can sign in as you and then sees it too; each time is written to the audit log.',
      {
        name: chineseName,
      },
    )
    expect(chinese).not.toContain(' ')
    expect(zh('{count} iCloud accounts need attention', { count: 2 })).toMatch(/^2 /)
    expect(en('{count} iCloud accounts need attention', { count: 2 })).toBe(
      '2 iCloud accounts need attention',
    )
    expect(joinNames('zh-TW', ['Ming Wang', 'Hua Wang'])).toBe('Ming Wang\u3001Hua Wang')
    expect(joinNames('zh-TW', ['Ming', chineseName, 'Hua'])).toMatch(/^Ming\u3001\S+ ?\S* Hua$/)
  })
})
