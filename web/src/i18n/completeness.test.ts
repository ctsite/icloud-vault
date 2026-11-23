/// <reference types="node" />
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

import { describe, expect, it } from 'vitest'

import { extractKeys, placeholders } from './extract'
import zhTW from './locales/zh-TW.json'

import i18n, { languages, matchLanguage, nativeName } from '@/i18n'

/**
 * The translation check. Keys are found in the source (see extract.ts), not
 * listed by hand: every key has a Traditional Chinese translation, the file
 * has nothing the source no longer uses, placeholders match, and no call
 * computes its text.
 */
const catalog = zhTW as Record<string, string>
const srcDir = join(process.cwd(), 'src')
// The development-only pages (src/dev) are English and never translated, so
// their text neither ships nor needs translating; they are checked below.
const devDir = join(srcDir, 'dev')
const extracted = extractKeys(srcDir, [devDir])
const { dynamic } = extracted
// Every message the server can send (crates/icv-server/messages.json) needs a
// translation too, whether or not the website names it in its own code.
const serverMessagesFile = join(process.cwd(), '..', 'crates', 'icv-server', 'messages.json')
const serverMessages = (
  JSON.parse(readFileSync(serverMessagesFile, 'utf8')) as { message: string }[]
).map((entry) => entry.message)
const keys = [
  ...extracted.keys,
  ...serverMessages.map((english) => ({
    key: english,
    english,
    context: null,
    plural: false,
    where: 'crates/icv-server/messages.json',
  })),
]
const byKey = new Map(keys.map((entry) => [entry.key, entry]))
const pluralForms = /_(zero|one|two|few|many|other)$/

function entryFor(key: string): string | undefined {
  return catalog[key] ?? catalog[`${key}_other`]
}

describe('translations', () => {
  it('knows every message the server can send', () => {
    expect(serverMessages.length).toBeGreaterThan(100)
  })

  it('finds the keys in the source', () => {
    expect(keys.length).toBeGreaterThan(300)
    expect(byKey.has('Sign in')).toBe(true)
    expect(byKey.has('Done_step')).toBe(true)
  })

  it('has no call that computes its text (the check could not see it)', () => {
    expect(dynamic).toEqual([])
  })

  it('translates every key into Traditional Chinese', () => {
    const missing = [...byKey.keys()].filter((key) => entryFor(key) === undefined)
    expect(missing).toEqual([])
  })

  it('has no entries the source does not use', () => {
    const unused = Object.keys(catalog).filter((key) => {
      if (key === '@language') return false
      return !byKey.has(key) && !byKey.has(key.replace(pluralForms, ''))
    })
    expect(unused).toEqual([])
  })

  it('keeps the placeholders of each key', () => {
    const different: string[] = []
    for (const [key, translation] of Object.entries(catalog)) {
      if (key === '@language') continue
      const entry = byKey.get(key) ?? byKey.get(key.replace(pluralForms, ''))
      if (!entry) continue
      const want = placeholders(entry.english).filter((name) => name !== '{count}')
      const got = placeholders(translation).filter((name) => name !== '{count}')
      if (JSON.stringify(want) !== JSON.stringify(got)) different.push(`${key} → ${translation}`)
    }
    expect(different).toEqual([])
  })

  it('leaves the space beside a placeholder to the spacing rule', () => {
    // A value may be Latin or Chinese, so spacing.ts decides at run time.
    const hardSpaced = Object.entries(catalog).filter(([, text]) =>
      /\} \p{Script=Han}|\p{Script=Han} \{/u.test(text),
    )
    expect(hardSpaced).toEqual([])
  })

  it('has no empty translations', () => {
    expect(Object.entries(catalog).filter(([, text]) => text.trim() === '')).toEqual([])
  })
})

describe('the development-only pages', () => {
  it('write their own text in English, through a fixed English t', () => {
    const files = readdirSync(devDir, { recursive: true, encoding: 'utf8' })
      .filter((name) => /\.tsx?$/.test(name))
      .map((name) => readFileSync(join(devDir, name), 'utf8'))
    expect(files.length).toBeGreaterThan(0)
    // The app's translating t would make their text need translations.
    const translating = /const \{ t\b[^}]*\} = useTranslation\(\)|return useTranslation\(\)/
    expect(files.filter((text) => translating.test(text))).toEqual([])
    expect(files.some((text) => text.includes('getFixedT(sourceLanguage)'))).toBe(true)
  })

  it('need no entry in the translation file', () => {
    const dev = extractKeys(devDir)
    const devOnly = dev.keys.filter((entry) => !byKey.has(entry.key)).map((entry) => entry.key)
    expect(devOnly.length).toBeGreaterThan(0)
    expect(devOnly.filter((key) => key in catalog)).toEqual([])
  })
})

describe('languages', () => {
  it('are English (no file) and one per translation file', () => {
    expect(languages).toEqual(['en', 'zh-TW'])
    expect(i18n.getResourceBundle('en', 'translation')).toBeUndefined()
    expect(nativeName('en')).toBe('English')
    expect(nativeName('zh-TW')).toBe(catalog['@language'])
  })

  it('show English text as it is, with placeholders filled, when nothing is translated', () => {
    const t = i18n.getFixedT('en')
    expect(t('Sign in')).toBe('Sign in')
    expect(
      t('{count} need attention', { count: 1, defaultValue_one: '{count} needs attention' }),
    ).toBe('1 needs attention')
    expect(
      t('{count} need attention', { count: 2, defaultValue_one: '{count} needs attention' }),
    ).toBe('2 need attention')
    expect(t('A sentence nobody translated, {name}.', { name: 'Ming' })).toBe(
      'A sentence nobody translated, Ming.',
    )
  })

  it('tell meanings apart by context', () => {
    const zh = i18n.getFixedT('zh-TW')
    expect(zh('Done')).toBe(catalog.Done)
    expect(zh('Done', { context: 'step' })).toBe(catalog.Done_step)
    expect(i18n.getFixedT('en')('Done', { context: 'step' })).toBe('Done')
  })

  it('follow the browser, with Chinese only for Traditional Chinese, else English', () => {
    expect(matchLanguage(['zh-TW'])).toBe('zh-TW')
    expect(matchLanguage(['zh-Hant-HK'])).toBe('zh-TW')
    expect(matchLanguage(['zh-HK', 'en'])).toBe('zh-TW')
    expect(matchLanguage(['zh-CN', 'en-GB'])).toBe('en')
    expect(matchLanguage(['fr-FR', 'de'])).toBeNull()
    expect(matchLanguage(['en-US'])).toBe('en')
  })
})
