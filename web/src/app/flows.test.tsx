import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'

import { App } from './app'

import i18n from '@/i18n'
import { mockPassword, mockSetupCode, mockTotpCode } from '@/mocks/db'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function renderAt(path: string) {
  await act(() => i18n.changeLanguage('en'))
  window.history.replaceState(null, '', path)
  return render(<App />)
}

async function signIn(username: string) {
  const user = userEvent.setup()
  await user.type(await screen.findByLabelText('User name'), username)
  await user.type(screen.getByLabelText('Password'), mockPassword)
  await user.click(screen.getByRole('button', { name: 'Sign in' }))
  return user
}

describe('signing in', () => {
  it('shows what went wrong and keeps the user on the page', async () => {
    await renderAt('/')
    const user = userEvent.setup()
    await user.type(await screen.findByLabelText('User name'), 'hua')
    await user.type(screen.getByLabelText('Password'), 'not the password')
    await user.click(screen.getByRole('button', { name: 'Sign in' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'The user name or password is not right. 4 more failed tries lock sign-in for 15 minutes.',
    )
    expect(screen.getByLabelText('Password')).toHaveAttribute('aria-invalid', 'true')
    expect(window.location.pathname).toBe('/login')
  })

  it('asks for empty fields instead of sending them', async () => {
    await renderAt('/login')
    const user = userEvent.setup()
    await user.click(await screen.findByRole('button', { name: 'Sign in' }))
    expect(screen.getByText('Enter your user name.')).toBeInTheDocument()
  })

  it('goes through two-step verification to the page asked for', async () => {
    await renderAt('/settings/security')
    await waitFor(() => expect(window.location.pathname).toBe('/login'))
    expect(window.location.search).toBe('?next=%2Fsettings%2Fsecurity')
    const user = await signIn('meiling')
    expect(
      await screen.findByRole('heading', { name: 'Two-step verification' }),
    ).toBeInTheDocument()
    expect(screen.getByText(/Vault for iCloud \(meiling\)/)).toBeInTheDocument()
    await user.type(screen.getByLabelText('Digit 1'), '000000')
    expect(await screen.findByRole('alert')).toHaveTextContent('That code is wrong')
    await user.type(screen.getByLabelText('Digit 1'), mockTotpCode)
    expect(
      await screen.findByRole('heading', { name: 'Sign-in and security', level: 1 }),
    ).toBeInTheDocument()
    expect(window.location.pathname).toBe('/settings/security')
  })

  it('signs a user in with a recovery code', async () => {
    await renderAt('/login')
    const user = await signIn('meiling')
    await user.click(await screen.findByRole('button', { name: 'Use a recovery code' }))
    await user.type(screen.getByLabelText('Recovery code'), 'PW7Q-3XNA')
    await user.click(screen.getByRole('button', { name: 'Verify' }))
    expect(await screen.findByRole('heading', { name: 'Photos', level: 1 })).toBeInTheDocument()
  })
})

describe('navigation by role', () => {
  it('shows a user no administration, and refuses its pages', async () => {
    mock.reset('user')
    await renderAt('/')
    const main = await screen.findByRole('navigation', { name: 'Main' })
    expect(within(main).getByRole('link', { name: 'Photos' })).toHaveAttribute(
      'aria-current',
      'page',
    )
    window.history.pushState(null, '', '/settings/accounts')
    await act(() => window.dispatchEvent(new PopStateEvent('popstate')))
    const settings = await screen.findByRole('navigation', { name: 'Settings' })
    expect(within(settings).getByRole('link', { name: 'iCloud accounts' })).toHaveAttribute(
      'aria-current',
      'page',
    )
    expect(within(settings).queryByRole('link', { name: 'Users and access' })).toBeNull()
    expect(within(settings).queryByRole('link', { name: 'Overview' })).toBeNull()
    window.history.pushState(null, '', '/admin/users')
    await act(() => window.dispatchEvent(new PopStateEvent('popstate')))
    expect(
      await screen.findByRole('heading', { name: 'Only administrators can see this page' }),
    ).toBeInTheDocument()
  })

  it('shows an administrator the administration group with its badges', async () => {
    mock.reset('admin')
    await renderAt('/admin/system')
    await waitFor(() => expect(window.location.pathname).toBe('/settings/system'))
    const admin = await screen.findByRole('navigation', { name: 'Settings and administration' })
    expect(
      await within(admin).findByRole('link', { name: /iCloud accounts.*2 need attention/ }),
    ).toBeInTheDocument()
    expect(
      within(admin).getByRole('link', { name: /About and updates.*New version/ }),
    ).toBeInTheDocument()
    expect(within(admin).getByRole('link', { name: /^System/ })).toHaveAttribute(
      'aria-current',
      'page',
    )
  })

  it('tells others that the super administrator can sign in as them', async () => {
    mock.reset('user')
    await renderAt('/settings/accounts')
    expect(
      await screen.findByText(
        'The super administrator, Ming Wang, can sign in as you and then sees it too; each time is written to the audit log.',
      ),
    ).toBeInTheDocument()
  })

  it('does not tell the super administrator about themselves', async () => {
    mock.reset('super-admin')
    await renderAt('/settings/accounts')
    await screen.findAllByText("Ming's iCloud")
    expect(screen.queryByText(/can sign in as you/)).toBeNull()
  })
})

describe('first-run setup', () => {
  it('goes from the setup code to the first super administrator, then to Photos', async () => {
    mock.reset('first-run')
    await renderAt('/')
    const user = userEvent.setup()
    expect(
      await screen.findByRole('heading', { name: 'Welcome to Vault for iCloud' }),
    ).toBeInTheDocument()
    await user.type(screen.getByLabelText('Setup code'), 'WRONG-CODE')
    await user.click(screen.getByRole('button', { name: 'Continue' }))
    expect(await screen.findByText(/That setup code is not right/)).toBeInTheDocument()
    await user.clear(screen.getByLabelText('Setup code'))
    await user.type(screen.getByLabelText('Setup code'), mockSetupCode)
    await user.click(screen.getByRole('button', { name: 'Continue' }))

    expect(
      await screen.findByRole('heading', { name: 'Create the super administrator' }),
    ).toBeInTheDocument()
    expect(
      screen.getByText('This account manages every user and iCloud account'),
    ).toBeInTheDocument()
    await user.type(screen.getByLabelText('User name'), 'ming')
    await user.type(screen.getByLabelText('Display name'), 'Ming Wang')
    // Any password that is not empty is accepted; the meter only advises.
    await user.type(screen.getByLabelText('Password'), 'short')
    expect(screen.getByText('Strength: weak')).toBeInTheDocument()
    await user.clear(screen.getByLabelText('Password'))
    await user.click(screen.getByRole('button', { name: 'Create and continue' }))
    expect(screen.getByText('Enter a password.')).toBeInTheDocument()
    await user.type(screen.getByLabelText('Password'), 'Correct-Horse-Battery-Staple-42')
    await user.type(
      screen.getByLabelText('Enter the password again'),
      'Correct-Horse-Battery-Staple-42',
    )
    expect(screen.getByText('The passwords match')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Create and continue' }))

    expect(
      await screen.findByRole('heading', { name: 'Set up two-step verification' }),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /Skip for now/ }))
    expect(
      await screen.findByRole('heading', { name: 'Add the first iCloud account' }),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Skip for now and go to Photos' }))
    expect(await screen.findByRole('heading', { name: 'Photos', level: 1 })).toBeInTheDocument()
    await waitFor(() =>
      expect(
        screen.getByRole('button', { name: 'Ming Wang: settings and account' }),
      ).toBeInTheDocument(),
    )
  })
})

describe('when the session ends', () => {
  it("sends the person to sign in and shows the next user none of the previous user's data", async () => {
    mock.reset('user')
    await renderAt('/settings/notifications')
    await screen.findByRole('heading', { name: 'Notifications', level: 1 })
    // The session expires on the server; the next request finds it gone.
    mock.db.session.state = 'anonymous'
    mock.db.session.userId = null
    // Qiang's temporary password was replaced long ago in this story.
    const qiang = mock.db.users.find((u) => u.username === 'qiang')
    if (qiang) qiang.mustChangePassword = false
    const user = userEvent.setup()
    await user.click(await screen.findByRole('switch', { name: /ntfy/ }))
    expect(await screen.findByRole('heading', { name: 'Sign in' })).toBeInTheDocument()
    await user.type(screen.getByLabelText('User name'), 'qiang')
    await user.type(screen.getByLabelText('Password'), mockPassword)
    await user.click(screen.getByRole('button', { name: 'Sign in' }))
    expect(
      await screen.findByRole('heading', { name: 'Notifications', level: 1 }),
    ).toBeInTheDocument()
    // The next user's accounts, not even for a moment the last one's from the cache.
    window.history.pushState(null, '', '/settings/accounts')
    await act(() => window.dispatchEvent(new PopStateEvent('popstate')))
    expect(screen.queryByText("Hua's iCloud")).toBeNull()
    expect(await screen.findAllByText("Dad's iCloud")).not.toHaveLength(0)
    expect(screen.queryByText("Hua's iCloud")).toBeNull()
  })
})

describe('when something is due first', () => {
  it('asks for a new password after an administrator set one, then goes on', async () => {
    await renderAt('/settings/security')
    const user = await signIn('qiang')
    expect(
      await screen.findByRole('heading', { name: 'Choose a new password' }),
    ).toBeInTheDocument()
    expect(window.location.pathname).toBe('/required')
    expect(window.location.search).toBe('?next=%2Fsettings%2Fsecurity')
    // The API refuses everything else meanwhile.
    const refused = await fetch(new URL('/api/v1/accounts', window.location.href))
    expect(refused.status).toBe(403)
    expect(((await refused.json()) as { code: string }).code).toBe('auth.password_change_required')
    await user.type(screen.getByLabelText('Temporary password'), mockPassword)
    await user.type(screen.getByLabelText('New password'), 'a brand new sentence of mine')
    await user.type(
      screen.getByLabelText('Enter the new password again'),
      'a brand new sentence of mine',
    )
    await user.click(screen.getByRole('button', { name: 'Save and continue' }))
    expect(
      await screen.findByRole('heading', { name: 'Sign-in and security', level: 1 }),
    ).toBeInTheDocument()
    expect(mock.db.users.find((u) => u.username === 'qiang')?.mustChangePassword).toBe(false)
  })

  it('asks for two-step verification when the site requires it', async () => {
    mock.reset('signed-out')
    mock.db.settings.requireTotp = true
    await renderAt('/')
    await signIn('hua')
    expect(
      await screen.findByRole('heading', { name: 'Set up two-step verification' }),
    ).toBeInTheDocument()
    expect(screen.getByText(/asks everyone to use two-step verification/)).toBeInTheDocument()
    expect(window.location.pathname).toBe('/required')
  })
})
