/// <reference types="vitest/config" />
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { msw } from 'msw/vite'
import { defineConfig, type Plugin } from 'vite'

import { contentSecurityPolicy } from './csp.ts'

const src = fileURLToPath(new URL('./src', import.meta.url))

/**
 * Modes:
 * - `development` (`npm run dev`): mock API in the browser, development extras.
 * - `api` (`npm run dev:api`): proxies `/api` to a running server, development extras.
 * - `e2e` (`npm run build:e2e`): an optimised build with the mock API and the
 *   extras, written to `dist-e2e/` for the end-to-end tests.
 * - `production` (`npm run build`): the build the server embeds, in `dist/`.
 *   No mock code, no service worker, no design-system page.
 */
export default defineConfig(({ mode }) => {
  const mock = mode === 'development' || mode === 'e2e' || mode === 'test'
  const extras = mock || mode === 'api'
  const apiTarget = process.env.ICV_API_TARGET ?? 'http://127.0.0.1:8080'

  return {
    plugins: [react(), tailwindcss(), mock && msw(), preloadLatinFont(), fontLicences()],
    resolve: {
      alias: [
        {
          find: '@/dev/extras',
          replacement: `${src}/dev/${extras ? 'extras' : 'none'}.ts`,
        },
        { find: '@', replacement: src },
      ],
    },
    define: {
      __MOCK_API__: JSON.stringify(mock),
    },
    build: {
      outDir: mode === 'e2e' ? 'dist-e2e' : 'dist',
      emptyOutDir: true,
      target: 'es2022',
      // No data: URIs, so the policy can stay at font-src 'self'.
      assetsInlineLimit: 0,
      reportCompressedSize: true,
      chunkSizeWarningLimit: 400,
    },
    server: {
      port: 5173,
      strictPort: false,
      proxy:
        mode === 'api'
          ? { '/api': { target: apiTarget, changeOrigin: false, ws: false } }
          : undefined,
    },
    preview: {
      port: 4173,
      strictPort: true,
      // The policy the server is expected to send; the end-to-end tests run under it.
      headers: { 'Content-Security-Policy': contentSecurityPolicy },
    },
    test: {
      environment: 'jsdom',
      setupFiles: ['./src/test/setup.ts'],
      include: ['src/**/*.test.{ts,tsx}'],
      restoreMocks: true,
      css: false,
    },
  }
})

/** Preloads the Latin Instrument Sans file, so the first paint already uses it. */
function preloadLatinFont(): Plugin {
  return {
    name: 'icv:preload-latin-font',
    apply: 'build',
    transformIndexHtml: {
      order: 'post',
      handler(_html, ctx) {
        const file = Object.keys(ctx.bundle ?? {}).find((name) =>
          /instrument-sans-latin-wght-normal-[\w-]+\.woff2$/.test(name),
        )
        if (!file) return []
        return [
          {
            tag: 'link',
            attrs: {
              rel: 'preload',
              href: `/${file}`,
              as: 'font',
              type: 'font/woff2',
              crossorigin: '',
            },
            injectTo: 'head',
          },
        ]
      },
    },
  }
}

/** Ships the SIL Open Font License of each bundled font next to the files. */
function fontLicences(): Plugin {
  const packages = [
    '@fontsource-variable/instrument-sans',
    '@fontsource-variable/noto-sans-tc',
    '@fontsource/ibm-plex-mono',
  ]
  return {
    name: 'icv:font-licences',
    apply: 'build',
    generateBundle() {
      const text = packages
        .map((name) => {
          const path = fileURLToPath(new URL(`./node_modules/${name}/LICENSE`, import.meta.url))
          return `${name}\n${'='.repeat(name.length)}\n\n${readFileSync(path, 'utf8').trim()}\n`
        })
        .join('\n\n')
      this.emitFile({ type: 'asset', fileName: 'licenses/fonts.txt', source: text })
    },
  }
}
