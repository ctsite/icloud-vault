import { fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState } from 'react'
import { beforeAll, describe, expect, it, vi } from 'vitest'

import { OtpInput } from './otp-input'

import i18n from '@/i18n'

function Harness({ onComplete }: { onComplete: (value: string) => void }) {
  const [value, setValue] = useState('')
  return (
    <>
      <span id="label">Code</span>
      <OtpInput value={value} onChange={setValue} onComplete={onComplete} labelledBy="label" />
      <output data-testid="value">{value}</output>
    </>
  )
}

function box(n: number) {
  return screen.getByLabelText(`Digit ${n}`)
}

describe('OtpInput', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('en')
  })

  it('moves to the next box as digits are typed and reports the whole code', async () => {
    const done = vi.fn()
    render(<Harness onComplete={done} />)
    const user = userEvent.setup()
    await user.click(box(1))
    await user.keyboard('12a3456')
    expect(screen.getByTestId('value')).toHaveTextContent('123456')
    expect(done).toHaveBeenCalledWith('123456')
    expect(screen.getByRole('group', { name: 'Code' })).toBeInTheDocument()
  })

  it('fills every box from a pasted code, ignoring spaces and dashes', () => {
    const done = vi.fn()
    render(<Harness onComplete={done} />)
    fireEvent.paste(box(1), { clipboardData: { getData: () => '246 810' } })
    expect(screen.getByTestId('value')).toHaveTextContent('246810')
    expect(done).toHaveBeenCalledWith('246810')
  })

  it('goes back a box with Backspace', async () => {
    render(<Harness onComplete={() => undefined} />)
    const user = userEvent.setup()
    await user.click(box(1))
    await user.keyboard('123')
    await user.keyboard('{Backspace}{Backspace}')
    expect(screen.getByTestId('value')).toHaveTextContent(/^1$/)
    expect(box(2)).toHaveFocus()
  })
})
