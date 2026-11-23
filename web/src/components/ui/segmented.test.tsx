import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'

import { SegmentedControl } from './segmented'

describe('SegmentedControl', () => {
  it('changes value and never clears it', async () => {
    const change = vi.fn()
    render(
      <SegmentedControl
        aria-label="Theme"
        value="light"
        onValueChange={change}
        options={[
          { value: 'light', label: 'Light' },
          { value: 'dark', label: 'Dark' },
        ]}
      />,
    )
    const user = userEvent.setup()
    await user.click(screen.getByRole('radio', { name: 'Light' }))
    expect(change).not.toHaveBeenCalled()
    await user.click(screen.getByRole('radio', { name: 'Dark' }))
    expect(change).toHaveBeenCalledWith('dark')
  })
})
