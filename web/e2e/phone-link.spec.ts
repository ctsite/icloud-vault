import {
  enT,
  expect,
  expectNoHorizontalScroll,
  open,
  scan,
  test,
  zhT,
  type Translate,
} from './fixtures'
import {
  linkForSomeoneElseWithKeyboard,
  linkWithKeyboard,
  linkWithMouse,
  signInAgainWithKeyboard,
  signInAgainWithPasswordByKeyboard,
} from './link-flows'
import { heading, nextButton, toCode, toOptions } from './link-steps'

const languages: [string, Translate, string][] = [
  ['Traditional Chinese', zhT, 'zh-TW'],
  ['English', enT, 'en-US'],
]

for (const [language, tr, locale] of languages) {
  test.describe(`linking on a phone, ${language}`, () => {
    test.use({ locale })

    test('the whole flow with the keyboard alone', async ({ page }) => {
      await linkWithKeyboard(page, tr)
    })

    test('signing in again with the keyboard alone', async ({ page }) => {
      await signInAgainWithKeyboard(page, tr)
    })

    test('signing in again with a password, keyboard alone', async ({ page }) => {
      await signInAgainWithPasswordByKeyboard(page, tr)
    })

    test('an administrator links for someone else with the keyboard alone', async ({ page }) => {
      await linkForSomeoneElseWithKeyboard(page, tr)
    })
  })
}

test.describe('linking on a phone', () => {
  test('each step is one screen with Next fixed at the bottom; axe and no sideways scrolling', async ({
    page,
  }) => {
    await linkWithMouse(page, zhT)
  })

  test('the main button stays at the bottom, also on a long step', async ({ page }) => {
    await open(page, '/link', 'user')
    const viewport = page.viewportSize()
    const bottom = async () => {
      const box = await nextButton(page, zhT).boundingBox()
      return (box?.y ?? 0) + (box?.height ?? 0)
    }
    expect(viewport && viewport.height - (await bottom())).toBeLessThan(40)
    await toOptions(page, zhT)
    expect(viewport && viewport.height - (await bottom())).toBeLessThan(40)
    await expectNoHorizontalScroll(page)
    // The header goes back a step; the first step's cancels.
    await page.getByRole('button', { name: zhT('Back', {}, 'step') }).click()
    await expect(heading(page, zhT, 'Choose a backup folder')).toBeVisible()
  })

  test('the code step and its error, in dark mode', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark' })
    await open(page, '/link', 'user')
    await toCode(page, zhT)
    await scan(page)
    await page.keyboard.type('481290')
    await expect(page.getByRole('alert')).toBeVisible()
    await scan(page)
  })
})

test.describe('linking on a phone, dark', () => {
  test.use({ colorScheme: 'dark' })

  test('every step passes axe without sideways scrolling', async ({ page }) => {
    await linkWithMouse(page, zhT)
  })
})
