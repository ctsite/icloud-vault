import { defineConfig, devices } from '@playwright/test'

/**
 * The full-stack tests: the real server (`icloud-vault serve`, with this
 * website embedded) and Chrome, no mock. Run them with
 * `npm run test:fullstack`, which builds both first (scripts/fullstack.mjs).
 * Each test starts its own server on free ports with a temporary data folder.
 */
export default defineConfig({
  testDir: 'fullstack',
  outputDir: 'test-results/fullstack',
  fullyParallel: true,
  workers: 3,
  timeout: 90_000,
  expect: { timeout: 10_000 },
  reporter: [['list']],
  use: {
    channel: 'chrome',
    headless: true,
    locale: 'zh-TW',
    timezoneId: 'Asia/Taipei',
    trace: 'retain-on-failure',
    // A control that never comes fails in seconds, not at the test's timeout.
    actionTimeout: 15_000,
    navigationTimeout: 20_000,
  },
  projects: [
    {
      name: 'desktop',
      use: {
        ...devices['Desktop Chrome'],
        channel: 'chrome',
        viewport: { width: 1440, height: 900 },
      },
    },
  ],
})
