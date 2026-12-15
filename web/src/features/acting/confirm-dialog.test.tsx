import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'

import { App } from '@/app/app'
import i18n from '@/i18n'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

/** Ming, the super administrator, on Meiling's page. */
async function renderUserPage() {
  mock.reset('super-admin')
  await act(() => i18n.changeLanguage('en'))
  window.history.replaceState(null, '', '/settings/users/u_meiling')
  render(<App />)
  return userEvent.setup()
}

async function openDialog(user: ReturnType<typeof userEvent.setup>) {
  // The page loads on demand: the first time takes longer.
  const begin = await screen.findByRole(
    'button',
    { name: 'Sign in as Meiling Chen' },
    { timeout: 10_000 },
  )
  await user.click(begin)
  const dialog = await screen.findByRole('dialog', { name: 'Sign in as Meiling Chen?' })
  const cancel = within(dialog).getByRole('button', { name: 'Cancel' })
  await waitFor(() => expect(cancel).toHaveFocus())
  return dialog
}

function acting(): boolean {
  return (mock.db.session.impersonatorId ?? null) !== null
}

describe('beginning to sign in as someone', () => {
  it('asks for no password and says whom it is for', async () => {
    const user = await renderUserPage()
    const dialog = await openDialog(user)
    expect(within(dialog).getByText('meiling, administrator. You are Ming Wang.')).toBeVisible()
    expect(
      within(dialog).getByText(
        "No password needed: it starts as soon as you press the button. Only Meiling Chen's hidden photos ask for your own password or passkey.",
      ),
    ).toBeVisible()
    expect(within(dialog).queryByLabelText(/password/i)).toBeNull()
    expect(within(dialog).queryByRole('button', { name: /passkey/i })).toBeNull()
    expect(
      within(dialog)
        .getAllByRole('button')
        .map((b) => b.textContent),
    ).toEqual(['Cancel', 'Sign in as Meiling Chen'])
  })

  it('does not begin on Enter or Esc, only on its button', async () => {
    const user = await renderUserPage()
    await openDialog(user)
    // Enter right away presses Cancel, which has the focus.
    await user.keyboard('{Enter}')
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(acting()).toBe(false)
    await openDialog(user)
    await user.keyboard('{Escape}')
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(acting()).toBe(false)
    const dialog = await openDialog(user)
    await user.click(within(dialog).getByRole('button', { name: 'Sign in as Meiling Chen' }))
    await waitFor(() => expect(window.location.pathname).toBe('/'))
    expect(acting()).toBe(true)
    expect(mock.db.session.userId).toBe('u_meiling')
  })
})
