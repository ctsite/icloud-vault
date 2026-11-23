import { enT, test, zhT, type Translate } from './fixtures'
import {
  accountFilter,
  closingTheViewerShowsTheLastItem,
  download,
  emptyStates,
  keyboardOnly,
  removalByAViewer,
  removalByTheOwner,
  removalByTheSuperAdministrator,
  scrollComesBack,
  scrubberJumpKeepsTilesInPlace,
  selectingWithThePointer,
  timelineShows,
  viewerReturnShowsLastViewed,
} from './timeline-flows'

function flows(tr: Translate) {
  test('shows the photos by day, light enough at any size', ({ page }) => timelineShows(page, tr))
  test('works from the keyboard alone', ({ page }) => keyboardOnly(page, tr))
  test('jumps with the scrubber and keeps tiles in place as days above load', ({ page }) =>
    scrubberJumpKeepsTilesInPlace(page, tr))
  test('comes back to the same place on back and forward', ({ page }) => scrollComesBack(page, tr))
  test('brings the item the viewer showed last into view', ({ page }) =>
    viewerReturnShowsLastViewed(page, tr))
  test('closing the viewer after stepping on shows the item it showed last', ({ page }) =>
    closingTheViewerShowsTheLastItem(page, tr))
  test('filters by account, listing only accounts the user sees', ({ page }) =>
    accountFilter(page, tr))
  test('selects with clicks, shift, a drag and a whole day', ({ page }) =>
    selectingWithThePointer(page, tr))
  test('lets the owner remove photos from the vault', ({ page }) => removalByTheOwner(page, tr))
  test('shows a viewer why removing is unavailable, and the mock refuses it', ({ page }) =>
    removalByAViewer(page, tr))
  test('lets the super administrator remove another account’s photos', ({ page }) =>
    removalByTheSuperAdministrator(page, tr))
  test('downloads the chosen items as one archive', ({ page }) => download(page, tr))
  test('says what to do with no account, and before the first sync', ({ page }) =>
    emptyStates(page, tr))
}

test.describe('the timeline', () => {
  flows(zhT)
})

test.describe('the timeline, dark', () => {
  test.use({ colorScheme: 'dark' })
  test('shows the photos by day', ({ page }) => timelineShows(page, zhT))
  test('selects, with the bar and the day checkboxes', ({ page }) =>
    selectingWithThePointer(page, zhT))
  test('shows a viewer why removing is unavailable', ({ page }) => removalByAViewer(page, zhT))
  test('says what to do with no account', ({ page }) => emptyStates(page, zhT))
})

test.describe('the timeline in English', () => {
  test.use({ locale: 'en-US' })
  flows(enT)
})
