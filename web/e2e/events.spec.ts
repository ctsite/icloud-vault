import { expect, open, test } from './fixtures'

test.describe('the event stream', () => {
  test('opens while signed in and sends progress of a running sync', async ({ page }) => {
    await open(page, '/', 'admin')
    await expect(page.locator('#main')).toBeVisible()
    const events = await page.evaluate(
      () =>
        new Promise<string[]>((resolve) => {
          const seen: string[] = []
          const source = new EventSource('/api/v1/events')
          for (const name of ['ready', 'sync.progress']) {
            source.addEventListener(name, (event) => {
              seen.push(`${name}:${(event as MessageEvent<string>).data.slice(0, 40)}`)
            })
          }
          setTimeout(() => {
            source.close()
            resolve(seen)
          }, 2500)
        }),
    )
    expect(events[0]).toBe('ready:{}')
    expect(events.some((event) => event.startsWith('sync.progress:{"accountId":"a_hua"'))).toBe(
      true,
    )
  })
})

test.describe("the mock's clock", () => {
  test("follows Playwright's fake clock, so long runs can be fast-forwarded", async ({ page }) => {
    await page.clock.install()
    await open(page, '/', 'admin')
    await expect(page.locator('#main')).toBeVisible()
    const status = () =>
      page.evaluate(async () => {
        const response = await fetch('/api/v1/accounts/a_hua')
        return ((await response.json()) as { status: string }).status
      })
    expect(await status()).toBe('syncing')
    // Hua's first sync has about 18 minutes to go.
    await page.clock.fastForward('20:00')
    expect(await status()).toBe('ok')
  })

  test.describe(() => {
    test.use({ serverMayGoAway: true })

    test('a server that goes away fails requests at network level until it is back', async ({
      page,
    }) => {
      await page.clock.install()
      await open(page, '/', 'admin', 'server-down-30s')
      await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
      const reach = () =>
        page.evaluate(async () => {
          try {
            return (await fetch('/api/v1/session')).status
          } catch {
            return 'unreachable'
          }
        })
      // Set while the page loads: it is already down.
      expect(await reach()).toBe('unreachable')
      await page.clock.fastForward('00:31')
      expect(await reach()).toBe(200)
    })
  })
})
