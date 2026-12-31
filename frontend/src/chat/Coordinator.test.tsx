// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { api } from '../api'
import type { ChatProps, Product } from '../types'
import { Coordinator } from './index'
import * as region from './region'

const props: ChatProps = {
  page: 'suites', product: {id: 'one', name: 'Documents'} as Product,
  context: {case_id: 'rename', variant: 'editor', revision: 'base'}, params: {}, open: true,
  navigate: vi.fn(), setContext: vi.fn(), refreshKey: 0, refresh: vi.fn(), onClose: vi.fn(),
}
const request = {id: 'abc', message: 'What failed?', context: props.context, page: props.page}
const answer = {...request, changes: [], status: 'answered', reply: 'The name was unchanged.'}

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

it('retains unsent text on collapse and isolates conversations by product', async () => {
  const user = userEvent.setup()
  const get = vi.spyOn(api, 'get').mockResolvedValueOnce([answer]).mockResolvedValueOnce([])
  const {rerender} = render(<Coordinator {...props} />)
  await screen.findByText(answer.reply)
  await user.type(screen.getByRole('textbox'), 'Check the reply')
  await user.click(screen.getByRole('button', {name: 'Close Coordinator'}))
  expect(props.onClose).toHaveBeenCalledOnce()
  rerender(<Coordinator {...props} open={false} />)
  expect(screen.queryByRole('textbox')).toBeNull()
  rerender(<Coordinator {...props} />)
  expect(screen.getByDisplayValue('Check the reply')).toBeTruthy()
  expect(screen.getByText(answer.reply)).toBeTruthy()
  expect(get).toHaveBeenCalledOnce()
  rerender(<Coordinator {...props} product={{...props.product, id: 'two', name: 'Albums'}} />)
  expect(screen.queryByText(answer.reply)).toBeNull()
  expect(screen.queryByDisplayValue('Check the reply')).toBeNull()
  await screen.findByText(/Ask about Albums/)
  expect(get).toHaveBeenLastCalledWith('/api/projects/two/chat', expect.any(AbortSignal))
})

it('offers run-specific questions only when a run is selected', async () => {
  vi.spyOn(api, 'get').mockResolvedValue([])
  const {rerender} = render(<Coordinator {...props} page="runs" context={{}} />)
  await screen.findByRole('button', {name: 'Which runs need review?'})
  rerender(<Coordinator {...props} page="runs" context={{run: 'campaign'}} />)
  expect(screen.getByRole('button', {name: 'What did this run verify?'})).toBeTruthy()
})

it('sends the preview only for the selected record, and supports multi-line input', async () => {
  const user = userEvent.setup()
  const image = 'data:image/png;base64,payload'
  vi.spyOn(region, 'captureRegion').mockReturnValue(image)
  vi.spyOn(api, 'get').mockResolvedValue([])
  const post = vi.spyOn(api, 'post').mockImplementation(async (_, input) => ({...answer, ...input as object}))
  const {rerender} = render(<Coordinator {...props} />)
  await user.click(await screen.findByRole('button', {name: 'Attach layout'}))
  expect(screen.getByRole('img').getAttribute('src')).toBe(image)
  expect(post).not.toHaveBeenCalled()
  rerender(<Coordinator {...props} context={{...props.context, variant: 'reader'}} />)
  expect(screen.queryByRole('img')).toBeNull()
  expect(screen.getByText(/Layout removed/)).toBeTruthy()
  await user.click(screen.getByRole('button', {name: 'Attach layout'}))
  await user.type(screen.getByRole('textbox'), 'Explain{Shift>}{Enter}{/Shift}this field')
  expect(post).not.toHaveBeenCalled()
  await user.keyboard('{Enter}')
  await screen.findByText(answer.reply)
  expect(post).toHaveBeenCalledWith('/api/projects/one/chat', expect.objectContaining({
    message: 'Explain\nthis field', image_data_url: image, context: {...props.context, variant: 'reader'},
  }))
  expect(screen.queryByRole('img')).toBeNull()
  expect(screen.getByDisplayValue('')).toBeTruthy()
})

it('offers history recovery and preserves text when the outcome is unknown', async () => {
  const user = userEvent.setup()
  const get = vi.spyOn(api, 'get').mockRejectedValueOnce(new Error('Offline')).mockResolvedValueOnce([])
  const post = vi.spyOn(api, 'post').mockRejectedValueOnce(new Error('Disconnected'))
  render(<Coordinator {...props} />)
  await user.click(await screen.findByRole('button', {name: 'Retry'}))
  await user.click(await screen.findByRole('button', {name: /What does this variant verify/}))
  await user.keyboard('{Enter}')
  expect(screen.getByDisplayValue('What does this variant verify?')).toBeTruthy()
  get.mockResolvedValueOnce({...answer, id: (post.mock.calls[0][1] as {id: string}).id})
  await user.click(await screen.findByRole('button', {name: 'Check status'}))
  await screen.findByText(answer.reply)
  expect(post).toHaveBeenCalledOnce()
})

it('rejects oversized UTF-8 text without losing it or sending a truncated request', async () => {
  vi.spyOn(api, 'get').mockResolvedValue([])
  const post = vi.spyOn(api, 'post')
  render(<Coordinator {...props} />)
  const value = '文'.repeat(5000)
  await screen.findByText(/Ask about Documents/)
  fireEvent.change(screen.getByRole('textbox'), {target: {value}})
  fireEvent.keyDown(screen.getByRole('textbox'), {key: 'Enter'})
  await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('12 KiB'))
  expect(screen.getByDisplayValue(value)).toBeTruthy()
  expect(post).not.toHaveBeenCalled()
})

it('keeps the reply visible when the composer grows unless the user scrolled away', async () => {
  let resize!: () => void
  const observe = vi.fn()
  vi.stubGlobal('ResizeObserver', class {
    constructor(callback: () => void) { resize = callback }
    observe = observe
    disconnect() {}
  })
  try {
    vi.spyOn(api, 'get').mockResolvedValue([answer])
    render(<Coordinator {...props} />)
    const reply = await screen.findByText(answer.reply)
    const log = screen.getByRole('log')
    await waitFor(() => expect(observe).toHaveBeenCalledWith(log))
    Object.defineProperty(reply.parentElement!, 'offsetTop', {value: 80})
    resize()
    expect(log.scrollTop).toBe(68)
    Object.defineProperty(log, 'scrollHeight', {value: 600})
    log.scrollTop = 5
    fireEvent.scroll(log)
    resize()
    expect(log.scrollTop).toBe(5)
  } finally {
    vi.unstubAllGlobals()
  }
})
