// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { Button, Drawer, Search, Status, duration, shortId } from './index'

afterEach(cleanup)

it('distinguishes failed checks from execution errors and unselected checks', () => {
  const groups = {
    pass: '✓',
    error: '!',
    blocked: '!',
    inconclusive: '!',
    fail: '×',
    running: '▶',
    queued: '○',
    not_run: '○',
    excluded: '–',
    aborted: '–',
  }
  for (const [status, mark] of Object.entries(groups)) {
    const { container, unmount } = render(<Status status={status} compact />)
    expect(container.querySelector('[aria-hidden]')?.textContent).toBe(mark)
    expect(container.querySelector('.sr-only')?.textContent?.toLowerCase()).toBe(
      status.replaceAll('_', ' '),
    )
    unmount()
  }
})

it('keeps modal work open while a save is busy', async () => {
  const close = vi.fn()
  const save = vi.fn()
  const user = userEvent.setup()
  render(
    <Drawer
      title="Update"
      busy
      onClose={close}
      footer={
        <Button busy onClick={save}>
          Submit
        </Button>
      }
    >
      Editor
    </Drawer>,
  )
  expect(screen.getByRole('dialog', { name: 'Update' })).toBeDefined()
  await user.click(screen.getByRole('button', { name: 'Close' }))
  await user.click(screen.getByRole('button', { name: 'Submit' }))
  expect(close).not.toHaveBeenCalled()
  expect(save).not.toHaveBeenCalled()
})

it('restores focus to a cleared filter', async () => {
  const update = vi.fn()
  render(<Search value="case" label="Find case" onChange={update} />)
  await userEvent.click(screen.getByRole('button', { name: 'Clear search' }))
  expect(update).toHaveBeenCalledWith('')
  expect(document.activeElement).toBe(screen.getByRole('searchbox'))
})

it('keeps concurrent UUIDs distinct and handles missing elapsed time', () => {
  expect(shortId('0194403d-3000-729d-8bc8-943947110798')).toBe('47110798')
  expect(duration(NaN)).toBe('—')
  expect(duration(72050)).toBe('1m 12s')
})
