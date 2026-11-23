/// <reference types="node" />
/**
 * Finds every translation key in the source, for the completeness test.
 *
 * A key is the English text of a call `t('…')` (also `i18n.t('…')`), of
 * `msg('…')` (messages the server sends, see server-messages.ts) and of
 * `<Trans i18nKey="…">`. A literal `context: '…'` option makes the key
 * `<text>_<context>`. Calls whose text is not a literal are reported, so
 * nothing escapes the check; the only one allowed is `serverText`, which
 * translates whatever message the server sent.
 */
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'

import ts from 'typescript'

export interface ExtractedKey {
  /** The catalog key: the English text, with `_<context>` when there is one. */
  key: string
  /** The English text alone, placeholders included. */
  english: string
  context: string | null
  /** Passed a count, so a language may give it plural forms. */
  plural: boolean
  where: string
}

export interface Extraction {
  keys: ExtractedKey[]
  /** Calls with a computed text, as `file:line`. */
  dynamic: string[]
}

const allowedDynamic = new Set(['serverText'])

function sourceFiles(dir: string, skip: readonly string[]): string[] {
  const out: string[] = []
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (skip.includes(path)) continue
    if (statSync(path).isDirectory()) out.push(...sourceFiles(path, skip))
    else if (/\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) && !name.endsWith('.d.ts')) {
      out.push(path)
    }
  }
  return out
}

function literalText(node: ts.Node | undefined): string | null {
  if (!node) return null
  if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) return node.text
  return null
}

function enclosingFunctionName(node: ts.Node): string | null {
  const declaration = ts.findAncestor(node, ts.isFunctionDeclaration)
  return declaration?.name?.text ?? null
}

function isTranslateCall(call: ts.CallExpression): 't' | 'msg' | null {
  const callee = call.expression
  if (ts.isIdentifier(callee)) {
    if (callee.text === 't') return 't'
    if (callee.text === 'msg') return 'msg'
  }
  if (ts.isPropertyAccessExpression(callee) && callee.name.text === 't') return 't'
  return null
}

/**
 * Keys under `srcDir`, leaving out the directories in `skip` (absolute
 * paths): the development-only pages, whose own text stays English.
 */
export function extractKeys(srcDir: string, skip: readonly string[] = []): Extraction {
  const keys: ExtractedKey[] = []
  const dynamic: string[] = []
  for (const file of sourceFiles(srcDir, skip)) {
    const text = readFileSync(file, 'utf8')
    const source = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX)
    const where = (node: ts.Node) =>
      `${relative(srcDir, file)}:${source.getLineAndCharacterOfPosition(node.getStart()).line + 1}`

    const visit = (node: ts.Node) => {
      if (ts.isCallExpression(node)) {
        const kind = isTranslateCall(node)
        if (kind) {
          const english = literalText(node.arguments[0])
          if (english === null) {
            if (!allowedDynamic.has(enclosingFunctionName(node) ?? '')) dynamic.push(where(node))
          } else {
            let context: string | null = null
            let plural = false
            const options = node.arguments[1]
            if (options && ts.isObjectLiteralExpression(options)) {
              for (const property of options.properties) {
                const name =
                  property.name && ts.isIdentifier(property.name) ? property.name.text : null
                if (name === 'count') plural = true
                if (name === 'context' && ts.isPropertyAssignment(property)) {
                  context = literalText(property.initializer)
                  if (context === null) dynamic.push(where(node))
                }
              }
            }
            keys.push({
              key: context ? `${english}_${context}` : english,
              english,
              context,
              plural,
              where: where(node),
            })
          }
        }
      }
      if (ts.isJsxAttribute(node) && ts.isIdentifier(node.name) && node.name.text === 'i18nKey') {
        const english = node.initializer ? literalText(node.initializer) : null
        if (english === null) dynamic.push(where(node))
        else keys.push({ key: english, english, context: null, plural: false, where: where(node) })
      }
      ts.forEachChild(node, visit)
    }
    visit(source)
  }
  return { keys, dynamic }
}

/** The {placeholders} and <tags> of a text (tags are `<Trans>` markup), sorted. */
export function placeholders(text: string): string[] {
  return [...text.matchAll(/\{\w+\}|<\/?\w+>/g)].map((match) => match[0]).sort()
}
