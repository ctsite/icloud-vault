import { test } from './fixtures'
import {
  barsBeforeData,
  barsStayWhenAccountsArrive,
  barsMatchTheRealOnes,
  firstPaintIsTheFrame,
  gridPlaceholdersBeforeData,
  picturesByAddress,
  reactKeepsTheFrame,
  signedOutSeesNoGrid,
} from './loading-flows'

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`loading on a phone, ${scheme}`, () => {
    test.use({ colorScheme: scheme })

    test('the first paint is the photo pages’ frame, before any script', async ({ page }) => {
      await firstPaintIsTheFrame(page, scheme)
    })

    test('React draws the same frame in the same places while the session loads', async ({
      page,
    }) => {
      await reactKeepsTheFrame(page)
    })

    test('the grid shows its placeholders under the light, then the photos', async ({ page }) => {
      await gridPlaceholdersBeforeData(page, false)
    })
  })
}

test('the frame’s corner and tab bar are where the real ones will be', async ({ page }) => {
  await barsMatchTheRealOnes(page, true)
})

test('the sign-in page is plain, the viewer black, the files only the bar', async ({ page }) => {
  await picturesByAddress(page)
})

test('a browser signed out never shows a photo grid', async ({ page }) => {
  await signedOutSeesNoGrid(page)
})

test.describe('loading on a phone, with motion reduced', () => {
  test.use({ reducedMotion: 'reduce' })

  test('the grid’s placeholders stand still', async ({ page }) => {
    await gridPlaceholdersBeforeData(page, true)
  })
})

test('the real bars come first, usable while the grid waits for its data', async ({ page }) => {
  await barsBeforeData(page, true)
})

test('for a user who saw Files, nothing in the bars moves when the accounts arrive', async ({
  page,
}) => {
  await barsStayWhenAccountsArrive(page, true)
})
