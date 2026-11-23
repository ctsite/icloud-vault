/// <reference types="node" />
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'

import { describe, expect, it } from 'vitest'

import enDs from './locales/en.design-system.json'
import en from './locales/en.json'
import zhDs from './locales/zh-TW.design-system.json'
import zhTW from './locales/zh-TW.json'

import { errorCodes } from '@/api/errors'

interface Tree {
  [key: string]: Tree | string | string[]
}

function flatten(tree: Tree, prefix = ''): Map<string, string> {
  const out = new Map<string, string>()
  for (const [key, value] of Object.entries(tree)) {
    const path = prefix ? `${prefix}.${key}` : key
    if (typeof value === 'string') out.set(path, value)
    else if (Array.isArray(value)) value.forEach((item, i) => out.set(`${path}.${i}`, item))
    else for (const [k, v] of flatten(value, path)) out.set(k, v)
  }
  return out
}

const plural = /_(zero|one|two|few|many|other)$/

function base(key: string): string {
  return key.replace(plural, '')
}

function variables(text: string): string[] {
  return [...text.matchAll(/\{\{\s*([\w.]+)[^}]*\}\}/g)].map((m) => m[1] ?? '').sort()
}

function compare(zhTree: Tree, enTree: Tree) {
  const zh = flatten(zhTree)
  const enFlat = flatten(enTree)
  const zhBases = new Set([...zh.keys()].map(base))
  const enBases = new Set([...enFlat.keys()].map(base))
  return { zh, en: enFlat, zhBases, enBases }
}

describe.each([
  ['main', zhTW as Tree, en as Tree],
  ['design system', zhDs as Tree, enDs as Tree],
])('%s translations', (_name, zhTree, enTree) => {
  const { zh, en: enFlat, zhBases, enBases } = compare(zhTree, enTree)

  it('have the same keys in both languages', () => {
    expect([...zhBases].filter((k) => !enBases.has(k))).toEqual([])
    expect([...enBases].filter((k) => !zhBases.has(k))).toEqual([])
  })

  it('give English a singular and a plural wherever Chinese counts', () => {
    const missing = [...zh.keys()]
      .filter((k) => k.endsWith('_other'))
      .map(base)
      .filter((k) => !enFlat.has(`${k}_one`) || !enFlat.has(`${k}_other`))
    expect(missing).toEqual([])
  })

  it('use the same placeholders in both languages', () => {
    const differences: string[] = []
    for (const key of zhBases) {
      const zhText = zh.get(key) ?? zh.get(`${key}_other`) ?? ''
      const enText = enFlat.get(key) ?? enFlat.get(`${key}_other`) ?? ''
      const a = variables(zhText).filter((v) => v !== 'count')
      const b = variables(enText).filter((v) => v !== 'count')
      if (JSON.stringify(a) !== JSON.stringify(b))
        differences.push(`${key}: ${a.join()} / ${b.join()}`)
    }
    expect(differences).toEqual([])
  })

  it('have no empty strings except the deliberately empty ones', () => {
    const empty = [...zh.entries(), ...enFlat.entries()]
      .filter(
        ([key, text]) =>
          text.trim() === '' &&
          !key.endsWith('kind.unknown.body') &&
          !key.startsWith('c.stepDetails'),
      )
      .map(([key]) => key)
    expect(empty).toEqual([])
  })
})

describe('coverage of codes the website can receive', () => {
  const zh = flatten(zhTW)
  const enFlat = flatten(en)
  const has = (map: Map<string, string>, key: string) => map.has(key) || map.has(`${key}_other`)

  it('words every error code', () => {
    for (const code of errorCodes) {
      expect(has(zh, `errors.${code}`), code).toBe(true)
      expect(has(enFlat, `errors.${code}`), code).toBe(true)
    }
  })

  it('names every account status and role', () => {
    for (const status of ['new', 'ok', 'syncing', 'needs_reauth', 'error', 'disabled']) {
      expect(zh.has(`status.${status}`)).toBe(true)
      expect(enFlat.has(`status.${status}`)).toBe(true)
    }
    for (const role of ['super_admin', 'admin', 'user']) {
      expect(zh.has(`role.${role}`)).toBe(true)
    }
  })
})

/** Every literal key passed to t() in the source exists in the main translations. */
describe('keys used in the source', () => {
  const root = join(process.cwd(), 'src')
  const files: string[] = []
  const walk = (dir: string) => {
    for (const name of readdirSync(dir)) {
      const path = join(dir, name)
      if (statSync(path).isDirectory()) walk(path)
      else if (
        /\.tsx?$/.test(name) &&
        !name.endsWith('.test.ts') &&
        !name.endsWith('.test.tsx') &&
        !path.includes(join('dev', 'design-system'))
      ) {
        files.push(path)
      }
    }
  }
  walk(root)
  const zhKeys = new Set([...flatten(zhTW as Tree).keys()].map(base))

  it('finds no missing key', () => {
    const missing: string[] = []
    for (const file of files) {
      const text = readFileSync(file, 'utf8')
      for (const match of text.matchAll(/\bt\(\s*'([a-zA-Z][\w.]*)'/g)) {
        const key = match[1] ?? ''
        if (!zhKeys.has(key)) missing.push(`${file.slice(root.length + 1)}: ${key}`)
      }
      for (const match of text.matchAll(/i18nKey="([\w.]+)"/g)) {
        const key = match[1] ?? ''
        if (!zhKeys.has(key)) missing.push(`${file.slice(root.length + 1)}: ${key}`)
      }
    }
    expect(missing).toEqual([])
    expect(files.length).toBeGreaterThan(30)
  })
})
