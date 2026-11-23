import { defineConfig } from '@playwright/test'

/**
 * The photo grid's performance harness (`npm run perf:grid`), apart from the
 * end-to-end tests: it flings through 150,000 items on the e2e build and
 * reports frame times, long frames, the page's size and the mock's share of
 * the main thread. One worker, so runs don't compete with each other.
 */
const port = Number(process.env.ICV_E2E_PORT ?? 4173)

export default defineConfig({
  testDir: './e2e/perf',
  testMatch: /.*\.perf\.ts/,
  workers: 1,
  fullyParallel: false,
  retries: 0,
  timeout: 240_000,
  reporter: [['list']],
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    channel: 'chrome',
    headless: true,
    locale: 'zh-TW',
    timezoneId: 'Asia/Taipei',
  },
  webServer: {
    command: `npx vite preview --mode e2e --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}`,
    reuseExistingServer: false,
    timeout: 60_000,
  },
})
