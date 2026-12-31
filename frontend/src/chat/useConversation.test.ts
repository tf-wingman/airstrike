// @vitest-environment jsdom
import { act, cleanup, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { api, ApiError } from '../api'
import type { ChatProps, Context, Product } from '../types'
import { useConversation, type Turn } from './useConversation'

const id = 'd8c4d8e9-c39a-4175-863f-12464480fe98'
const path = '/api/projects/project/chat'
const context: Context = {
  suite: 'documents', case_id: 'rename', variant: 'viewer', revision: 'base',
  check_id: 'status', focused_field: 'expected', filters: {role: 'viewer'}, dirty: false, draft: true,
}
const turn: Turn = {
  id, page: 'suites', message: 'Change the expected reply.', context,
  created_at: '2026-12-31T00:00:00Z', status: 'pending', reply: 'Reading the selected case.',
  path: 'cases/rename.json', revision: 'base', changes: [],
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.spyOn(crypto, 'randomUUID').mockReturnValue(id)
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

async function conversation(history: Turn[] = []) {
  const props: ChatProps = {
    product: {id: 'project'} as Product, page: turn.page, context, params: {}, open: true,
    navigate: vi.fn(), setContext: vi.fn(), refreshKey: 0, refresh: vi.fn(), onClose: vi.fn(),
  }
  const sent = vi.fn()
  const get = vi.spyOn(api, 'get').mockResolvedValueOnce(history)
  const post = vi.spyOn(api, 'post')
  const hook = renderHook((p: ChatProps) => useConversation(p, sent), {initialProps: props})
  await act(async () => {})
  return { ...hook, get, post, sent, props }
}

it('keeps the selected variant and applies a reversible change once while collapsed', async () => {
  const {result, get, post, props, rerender, sent} = await conversation()
  post.mockResolvedValueOnce(turn).mockResolvedValueOnce({...turn, status: 'applied', revision: 'next'})
  get.mockResolvedValueOnce({...turn, status: 'proposed'})
  await act(async () => {
    result.current.send(turn.message, 'data:image/png;base64,payload')
    result.current.send(turn.message)
  })
  expect(sent).toHaveBeenCalledTimes(1)
  expect(post).toHaveBeenCalledWith(path, {
    id, message: turn.message, page: 'suites', context, image_data_url: 'data:image/png;base64,payload',
  })
  rerender({...props, open: false, context: {...context, variant: 'editor', revision: 'newer'}})
  await act(async () => vi.advanceTimersByTimeAsync(1000))
  expect(get).toHaveBeenLastCalledWith(path + '/' + id, expect.any(AbortSignal))
  expect(post).toHaveBeenLastCalledWith(path + '/' + id + '/control', {
    action: 'apply', revision: 'base', dirty: false,
  })
  expect(post).toHaveBeenCalledTimes(2)
  expect(props.refresh).toHaveBeenCalledOnce()
  expect(result.current.turns?.[0]).toMatchObject({status: 'applied', revision: 'next', context})
})

it('preserves an edit that began after the user sent a message', async () => {
  const {result, get, post, props, rerender} = await conversation()
  post.mockResolvedValueOnce(turn)
  get.mockResolvedValueOnce({...turn, status: 'proposed'})
  await act(async () => result.current.send(turn.message))
  rerender({...props, context: {...context, dirty: true}})
  await act(async () => vi.advanceTimersByTimeAsync(1000))
  await act(async () => result.current.control({...turn, status: 'proposed'}, 'apply'))
  rerender(props)
  expect(post).toHaveBeenCalledTimes(1)
  expect(result.current.turns?.[0].status).toBe('proposed')
  expect(props.refresh).not.toHaveBeenCalled()
})

it('requires an explicit decision on old proposals and destructive edits', async () => {
  const proposed = {...turn, status: 'proposed' as const}
  const {result, post, props} = await conversation([proposed])
  expect(post).not.toHaveBeenCalled()
  post.mockResolvedValueOnce({...turn, status: 'cancelled'})
  await act(async () => result.current.control(proposed, 'cancel'))
  expect(result.current.turns?.[0].status).toBe('cancelled')
  post.mockResolvedValueOnce({...turn, status: 'confirmation'})
  await act(async () => result.current.send(turn.message))
  expect(post).toHaveBeenCalledTimes(2)
  post.mockResolvedValueOnce({...turn, status: 'conflict'})
  await act(async () => result.current.control({...turn, status: 'confirmation'}, 'confirm'))
  expect(post).toHaveBeenLastCalledWith(path + '/' + id + '/control', {
    action: 'confirm', dirty: false, revision: 'base',
  })
  expect(result.current.turns?.[0].status).toBe('conflict')
  expect(props.refresh).not.toHaveBeenCalled()
})

it('reconciles a lost acknowledgement before accepting more work', async () => {
  const {result, get, post, sent} = await conversation()
  post.mockRejectedValueOnce(new Error('Disconnected'))
  await act(async () => result.current.send(turn.message))
  expect(sent).not.toHaveBeenCalled()
  expect(result.current.error).toContain('unknown')
  get.mockResolvedValueOnce({...turn, status: 'answered'})
  await act(async () => {
    result.current.send(turn.message)
    result.current.retry()
  })
  expect(get).toHaveBeenLastCalledWith(path + '/' + id)
  expect(post).toHaveBeenCalledTimes(1)
  expect(sent).toHaveBeenCalledOnce()
  expect(result.current.error).toBe('')
})

it('keeps the draft on a rejected send and ignores a late poll after cancellation', async () => {
  const {result, get, post, sent} = await conversation()
  post.mockRejectedValueOnce(new ApiError(409, 'Revision changed'))
  await act(async () => result.current.send(turn.message))
  expect(result.current.error).toContain('Revision changed')
  expect(sent).not.toHaveBeenCalled()
  post.mockResolvedValueOnce(turn).mockResolvedValueOnce({...turn, status: 'cancelled'})
  await act(async () => result.current.send(turn.message))
  let finish!: (reply: Turn) => void
  get.mockReturnValueOnce(new Promise<Turn>(resolve => { finish = resolve }))
  await act(async () => vi.advanceTimersByTimeAsync(1000))
  await act(async () => result.current.control(turn, 'cancel'))
  await act(async () => finish({...turn, status: 'proposed'}))
  expect(result.current.turns?.[0].status).toBe('cancelled')
  expect(post).toHaveBeenCalledTimes(3)
})
