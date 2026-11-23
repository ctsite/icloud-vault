import { defineConfig, devices } from '@playwright/test'

/**
 * End-to-end tests run against the optimised e2e build (`npm run build:e2e`,
 * the mock API included) served by `vite preview`, which sends the same
 * Content-Security-Policy as the server. They use the installed Google Chrome;
 * no browser is downloaded.
 */
/** `ICV_E2E_PORT` lets several checkouts run their tests at once. */
const port = Number(process.env.ICV_E2E_PORT ?? 4173)

export default defineConfig({
  testDir: './e2e',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? 'line' : [['list']],
  timeout: 30_000,
  expect: { timeout: 7_000 },
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    channel: 'chrome',
    headless: true,
    locale: 'zh-TW',
    timezoneId: 'Asia/Taipei',
    trace: 'retain-on-failure',
  },
  projects: [
    {
      name: 'desktop',
      use: {
        ...devices['Desktop Chrome'],
        channel: 'chrome',
        viewport: { width: 1440, height: 900 },
      },
      testIgnore: /phone(-[\w-]+)?\.spec\.ts/,
    },
    {
      name: 'phone',
      use: {
        channel: 'chrome',
        viewport: { width: 390, height: 844 },
        deviceScaleFactor: 3,
        isMobile: true,
        hasTouch: true,
      },
      testMatch: /(phone(-[\w-]+)?|smoke)\.spec\.ts/,
    },
  ],
  webServer: {
    command: `npx vite preview --mode e2e --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}`,
    // Never test against a server someone else started (possibly another build).
    reuseExistingServer: false,
    timeout: 60_000,
  },
})
