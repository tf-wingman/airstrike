// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { afterEach, expect, it, vi } from 'vitest'
import { ApiError } from '../../connection'
import type { Run, RunSummary } from '../../generated'
import { WorkspaceContext, type Workspace } from '../../workspace'
import { useRun } from './run-data'

const latest = { id: 'last', target_id: 'project', revision: 2 } as Run

function setup(read: ReturnType<typeof vi.fn>, initialProps = 'last', openRuns: RunSummary[] = []) {
  const workspace = {
    api: { run: read },
    target: { id: 'project' },
    latestRun: latest,
    runs: [],
    openRuns,
    stale: false,
  } as unknown as Workspace
  return renderHook((id: string) => useRun(id), {
    initialProps,
    wrapper: ({ children }: { children: ReactNode }) => (
      <WorkspaceContext.Provider value={workspace}>{children}</WorkspaceContext.Provider>
    ),
  })
}

afterEach(cleanup)

it('keeps an older linked run live until its final receipt arrives', async () => {
  const old = { ...latest, id: 'old' }
  const active = [{ id: old.id, revision: 2 }] as RunSummary[]
  const read = vi
    .fn()
    .mockResolvedValueOnce(old)
    .mockResolvedValueOnce({ ...old, revision: 3 })
    .mockResolvedValueOnce({ ...old, revision: 4, status: 'finished' })
  const { result, rerender } = setup(read, old.id, active)
  await waitFor(() => expect(result.current.run?.revision).toBe(2))
  active[0].revision = 3
  rerender(old.id)
  await waitFor(() => expect(result.current.run?.revision).toBe(3))
  active.pop()
  rerender(old.id)
  await waitFor(() => expect(result.current.run?.status).toBe('finished'))
  expect(read).toHaveBeenCalledTimes(3)
})

it('reuses current data and preserves a newer command receipt while the workspace refreshes', () => {
  const read = vi.fn()
  const { result } = setup(read)
  expect(result.current.run).toBe(latest)
  act(() => result.current.onUpdate({ ...latest, revision: 3 }))
  act(() => result.current.onUpdate({ ...latest, revision: 2 }))
  expect(result.current.run?.revision).toBe(3)
  expect(read).not.toHaveBeenCalled()
})

it('keeps stale history on disconnect but removes it on access denial', async () => {
  const read = vi
    .fn()
    .mockResolvedValueOnce({ ...latest, id: 'old' })
    .mockRejectedValueOnce(new Error('Disconnected'))
    .mockRejectedValueOnce(new ApiError('Unavailable', 'forbidden', 403))
  const { result } = setup(read, 'old')
  await waitFor(() => expect(result.current.run?.id).toBe('old'))
  act(() => result.current.reload())
  await waitFor(() => expect(result.current.stale).toBe(true))
  expect(result.current.run?.id).toBe('old')
  act(() => result.current.reload())
  await waitFor(() => expect(result.current.error).toBe('Unavailable'))
  expect(result.current.run).toBeUndefined()
})

it('aborts an outdated read and rejects responses for another Target', async () => {
  const read = vi
    .fn()
    .mockImplementationOnce(() => new Promise(() => {}))
    .mockResolvedValueOnce({ ...latest, id: 'older', target_id: 'other' })
    .mockResolvedValueOnce({ ...latest, id: 'older' })
  const { result, rerender } = setup(read, 'old')
  rerender('older')
  expect(read.mock.calls[0][1].aborted).toBe(true)
  await waitFor(() => expect(result.current.error).toMatch(/identity/))
  expect(result.current.run).toBeUndefined()
  act(() => result.current.reload())
  await waitFor(() => expect(result.current.run?.id).toBe('older'))
  expect(result.current.error).toBeUndefined()
  rerender('last')
  expect(result.current.run).toBe(latest)
})
