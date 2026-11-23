/**
 * The trash's actions on a list of items, before any grid chooses them: the
 * removal dialog, and the trash's bar (restore, clear now with its
 * question), with the permissions the server enforces.
 */
import { QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ReactNode } from 'react'
import { MemoryRouter } from 'react-router'
import { describe, expect, it, vi } from 'vitest'

import { LeftBar } from './left-bar'
import { TrashBar } from './trash-bar'

import { api, apiRequest } from '@/api/client'
import { createQueryClient, queryKeys } from '@/api/queries'
import type { AssetPage, AssetSummary } from '@/api/types'
import { RemoveFromVaultDialog } from '@/features/library/remove-dialog'
import i18n from '@/i18n'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await act(() => i18n.changeLanguage('en'))
  const client = createQueryClient()
  client.setQueryData(queryKeys.session, await api.session.get())
  client.setQueryData(queryKeys.accounts, await api.accounts.list())
  const wrap = (node: ReactNode) => (
    <QueryClientProvider client={client}>
      <MemoryRouter>{node}</MemoryRouter>
    </QueryClientProvider>
  )
  return wrap
}

const list = (query: string) => apiRequest<AssetPage>('GET', `/library/assets?${query}`)
const trashOf = async (account: string) =>
  (await list(`area=trash&accounts=${account}&limit=500`)).items.map((i) => i.id)

describe('the removal dialog', () => {
  it('says what happens, and moves the items to the trash', async () => {
    const wrap = await as('super-admin')
    const gone = (await list('accounts=a_ming&inIcloud=false&limit=2')).items
    const kept = (await list('accounts=a_ming&inIcloud=true&limit=1')).items
    const items: AssetSummary[] = [...gone, ...kept]
    const removed = vi.fn()
    const closed = vi.fn()
    render(
      wrap(<RemoveFromVaultDialog items={items} open onOpenChange={closed} onRemoved={removed} />),
    )
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Remove 3 items from the vault?',
    })
    expect(dialog).toHaveTextContent(
      'They go to the trash first and can be restored for 30 days; only then are they deleted from the NAS.',
    )
    expect(dialog).toHaveTextContent('Nothing changes in iCloud')
    expect(dialog).toHaveTextContent(
      '2 of them are only in the vault; once cleared from the trash, there is no other copy.',
    )
    expect(dialog).toHaveTextContent('Recorded in the audit log')
    const user = userEvent.setup()
    await user.click(within(dialog).getByRole('button', { name: 'Move to the trash' }))
    await waitFor(() => expect(removed).toHaveBeenCalledWith({ removed: 3, vaultOnly: 2 }))
    expect(closed).toHaveBeenCalledWith(false)
    expect((await trashOf('a_ming')).sort()).toEqual(items.map((i) => i.id).sort())
  })

  it('leaves out the vault-only line when every item is still in iCloud', async () => {
    const wrap = await as('user')
    const items = (await list('inIcloud=true&limit=1')).items
    render(wrap(<RemoveFromVaultDialog items={items} open onOpenChange={() => undefined} />))
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Remove 1 item from the vault?',
    })
    expect(dialog).toHaveTextContent('It goes to the trash first')
    expect(dialog).not.toHaveTextContent('only in the vault')
  })

  it("takes the black viewer's dark look when asked, and the page's theme otherwise", async () => {
    const wrap = await as('user')
    const items = (await list('limit=1')).items
    const { unmount } = render(
      wrap(
        <RemoveFromVaultDialog
          items={items}
          open
          onOpenChange={() => undefined}
          className="dark"
        />,
      ),
    )
    expect(await screen.findByRole('alertdialog')).toHaveClass('dark')
    unmount()
    render(wrap(<RemoveFromVaultDialog items={items} open onOpenChange={() => undefined} />))
    expect(await screen.findByRole('alertdialog')).not.toHaveClass('dark')
  })

  it("shows the server's refusal in place and changes nothing", async () => {
    // Meiling views Ming's account; the caller should not have offered this.
    const wrap = await as('admin')
    const items = (await list('accounts=a_ming&limit=1')).items
    render(wrap(<RemoveFromVaultDialog items={items} open onOpenChange={() => undefined} />))
    const user = userEvent.setup()
    await user.click(await screen.findByRole('button', { name: 'Move to the trash' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(
      "Only the account's owner or the super administrator can remove its photos from the vault.",
    )
    expect(await trashOf('a_ming')).toEqual([])
  })
})

describe("the trash's bar", () => {
  it('restores the chosen items', async () => {
    const wrap = await as('super-admin', 'trash-filled')
    const items = (await list('area=trash&accounts=a_ming')).items.slice(0, 2)
    const done = vi.fn()
    render(wrap(<TrashBar items={items} onClear={() => undefined} onDone={done} />))
    expect(screen.getByText('2 items selected')).toBeInTheDocument()
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: 'Restore' }))
    await waitFor(() => expect(done).toHaveBeenCalled())
    expect(await trashOf('a_ming')).toHaveLength(3)
  })

  it('asks before clearing, in the bar, and can be cancelled with Escape', async () => {
    const wrap = await as('super-admin', 'trash-filled')
    const items = (await list('area=trash&accounts=a_meiling')).items.slice(0, 3)
    const done = vi.fn()
    render(wrap(<TrashBar items={items} onClear={() => undefined} onDone={done} />))
    const user = userEvent.setup()
    const clearNow = screen.getByRole('button', { name: 'Clear now' })
    await user.click(clearNow)
    const question = screen.getByRole('alertdialog', { name: 'Clear these 3 items now?' })
    expect(question).toHaveAccessibleDescription(
      "Clearing deletes their files from the NAS, and they can't be restored. Photos in iCloud aren't affected.",
    )
    expect(clearNow).toHaveAttribute('aria-expanded', 'true')
    expect(within(question).getByRole('button', { name: 'Cancel' })).toHaveFocus()
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    expect(clearNow).toHaveFocus()
    expect(await trashOf('a_meiling')).toHaveLength(9)

    await user.click(clearNow)
    await user.click(screen.getByRole('button', { name: 'Clear 3 items' }))
    await waitFor(() => expect(done).toHaveBeenCalled())
    expect(await trashOf('a_meiling')).toHaveLength(6)
  })

  it('disables restoring and clearing for items of an account the user only views, saying why', async () => {
    const wrap = await as('admin', 'trash-filled')
    const his = (await list('area=trash&accounts=a_ming')).items.slice(0, 1)
    const hers = (await list('area=trash&accounts=a_meiling')).items.slice(0, 1)
    render(
      wrap(
        <TrashBar items={[...his, ...hers]} onClear={() => undefined} onDone={() => undefined} />,
      ),
    )
    const reason =
      '1 of the chosen items belong to iCloud accounts you only view. Only the owner or the super administrator can restore or clear them.'
    for (const name of ['Restore', 'Clear now']) {
      const button = screen.getByRole('button', { name })
      expect(button).toBeDisabled()
      expect(button).toHaveAccessibleDescription(reason)
    }
  })
})

describe('the bar of the review of what left iCloud', () => {
  it('says the photos wait in the trash first, and removes them through the dialog', async () => {
    const wrap = await as('super-admin')
    const items = (await list('accounts=a_ming&order=left&inIcloud=false&limit=4')).items
    const done = vi.fn()
    render(wrap(<LeftBar items={items} onCancel={() => undefined} onDone={done} />))
    expect(screen.getByText('4 items selected', { exact: false }).closest('p')).toHaveTextContent(
      '4 items selected; removed items stay in the trash for 30 days first',
    )
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: 'Remove from the vault' }))
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Remove 4 items from the vault?',
    })
    expect(dialog).toHaveTextContent('4 of them are only in the vault')
    await user.click(within(dialog).getByRole('button', { name: 'Move to the trash' }))
    await waitFor(() => expect(done).toHaveBeenCalled())
    expect((await trashOf('a_ming')).sort()).toEqual(items.map((i) => i.id).sort())
  })

  it('says one photo in the singular', async () => {
    const wrap = await as('super-admin')
    const items = (await list('accounts=a_ming&order=left&inIcloud=false&limit=1')).items
    render(wrap(<LeftBar items={items} onCancel={() => undefined} onDone={() => undefined} />))
    expect(screen.getByText('1 item selected')).toBeInTheDocument()
  })

  it("disables removing a viewer's choice, saying why", async () => {
    const wrap = await as('admin')
    const items = (await list('accounts=a_ming&order=left&inIcloud=false&limit=2')).items
    const cancel = vi.fn()
    render(wrap(<LeftBar items={items} onCancel={cancel} onDone={() => undefined} />))
    const remove = screen.getByRole('button', { name: 'Remove from the vault' })
    expect(remove).toBeDisabled()
    expect(remove).toHaveAccessibleDescription(
      '2 of the chosen photos belong to iCloud accounts you only view. Only the owner or the super administrator can remove them from the vault.',
    )
    await userEvent.setup().click(screen.getByRole('button', { name: 'Cancel' }))
    expect(cancel).toHaveBeenCalled()
  })

  it('has nothing to remove before anything is chosen', async () => {
    const wrap = await as('user')
    render(wrap(<LeftBar items={[]} onCancel={() => undefined} onDone={() => undefined} />))
    expect(screen.getByText('0 items selected')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Remove from the vault' })).toBeDisabled()
  })
})
