// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { useNavigation } from './navigation'

afterEach(() => {
  cleanup()
  history.replaceState(null, '', '/')
  vi.restoreAllMocks()
})

test('a shared link restores the product, revision and exact variant after switching views', async () => {
  const view = renderHook(useNavigation)
  const params = { case_id: 'DOC/1', revision: '94fa', variant: 'user & viewer' }
  act(() => { view.result.current.navigate('suites', params, 'first') })
  act(() => view.result.current.setContext(params))
  act(() => { view.result.current.navigate('runs', { run: 'run-2' }) })
  expect(view.result.current.context).toEqual({})
  expect(view.result.current.route.product).toBe('first')
  act(() => history.back())
  const expected = { section: 'suites', params, product: 'first' }
  await waitFor(() => expect(view.result.current.route).toEqual(expected))
  view.unmount()
  expect(renderHook(useNavigation).result.current.route).toEqual(expected)
})

test('cancelled changes keep the edited case and save can navigate immediately', async () => {
  const prompt = vi.spyOn(window, 'confirm').mockReturnValue(false)
  const { result } = renderHook(useNavigation)
  act(() => { result.current.navigate('suites', { case_id: 'C1' }, 'first') })
  act(() => result.current.setContext({ dirty: true, case_id: 'C1' }))
  const original = location.search
  const unload = new Event('beforeunload', { cancelable: true })
  window.dispatchEvent(unload)
  expect(unload.defaultPrevented).toBe(true)
  act(() => { result.current.navigate('plan', {}, 'second') })
  expect(location.search).toBe(original)
  act(() => history.back())
  await waitFor(() => expect(prompt).toHaveBeenCalledTimes(2))
  await waitFor(() => expect(location.search).toBe(original))
  expect(result.current.context.case_id).toBe('C1')
  act(() => {
    result.current.setContext({ dirty: false })
    result.current.navigate('plan', {}, 'second')
  })
  expect(prompt).toHaveBeenCalledTimes(2)
  expect(result.current.route.product).toBe('second')
})
