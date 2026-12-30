// @vitest-environment jsdom
import { act, cleanup, renderHook } from '@testing-library/react'
import { afterEach, expect, it } from 'vitest'
import type { ChatView } from '../generated'
import type { Page } from '../routes'
import { useDockState } from './chatDock'

const cell: ChatView = {
  target_id: 'first',
  page: 'matrix',
  revision: 3,
  kind: 'cell',
  key: 'publish',
  config: { format: 'PDF' },
  column: 'action:print',
  dirty: false,
}

afterEach(() => {
  cleanup()
  sessionStorage.clear()
})

it('keeps a pin while collapsed but never carries it into another page or Target', () => {
  const { result, rerender } = renderHook(
    ({ target, page }: { target: string; page: Page }) => useDockState(target, page),
    { initialProps: { target: 'first', page: 'matrix' as Page } },
  )
  act(() => result.current.pick(cell))
  expect(result.current.open).toBe(true)
  act(() => result.current.close())
  expect(result.current.selected).toEqual(cell)
  act(() => result.current.show())
  expect(sessionStorage.length).toBe(1)
  expect(sessionStorage.getItem('airstrike.chat.open')).toBe('true')
  rerender({ target: 'first', page: 'hosts' })
  expect(result.current.selected).toBeUndefined()
  act(() => result.current.pick(cell))
  expect(result.current.selected).toBeUndefined()
  act(() => result.current.show('lead', undefined, 'Private reference'))
  expect(result.current.reference).toBe('Private reference')
  rerender({ target: 'second', page: 'matrix' })
  expect(result.current.reference).toBe('')
  act(() => result.current.pick(cell))
  expect(result.current.selected).toBeUndefined()
})

it('cancels selection with Escape and opens the Coordinator on a fresh pick', () => {
  const { result } = renderHook(() => useDockState('first', 'matrix'))
  act(() => result.current.startPicking())
  expect(result.current.picking).toBe(true)
  act(() => void window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })))
  expect(result.current.picking).toBe(false)
  expect(result.current.open).toBe(false)
  act(() => result.current.show('discovery', '~discover'))
  act(() => result.current.startPicking())
  act(() => result.current.pick(cell))
  expect(result.current.picking).toBe(false)
  expect(result.current.open).toBe(true)
  expect(result.current.selected).toEqual(cell)
  expect(result.current.request).toEqual({ focus: 2 })
  act(() => result.current.clear())
  expect(result.current.selected).toBeUndefined()
})
