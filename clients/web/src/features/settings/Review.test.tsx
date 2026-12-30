// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { WorkspaceContext } from '../../workspace'
import { fixture } from './fixture'
import { Review, formatJson } from './Review'
import { changesBetween, parseDefinition } from './definition'

afterEach(cleanup)

function proposal() {
  const workspace = fixture({ access: 'operator' })
  const base = workspace.snapshot
  const proposed = parseDefinition('{"agents":[]}', base.definition)
  const props = {
    base,
    proposed,
    changes: changesBetween(base.definition, proposed),
    reason: 'Reviewed',
    back: vi.fn(),
    close: vi.fn(),
  }
  return { workspace, props }
}

it.each(['inferred', 'approved'] as const)(
  'explains how a changed %s entry will be recorded',
  (origin) => {
    const { workspace, props } = proposal()
    props.base.definition.dimensions.push({ key: 'os', name: 'System', values: ['linux'], origin })
    props.proposed = structuredClone(props.base.definition)
    props.proposed.dimensions[0].values.push('bsd')
    props.changes = changesBetween(props.base.definition, props.proposed)
    render(
      <WorkspaceContext.Provider value={workspace}>
        <Review {...props} />
      </WorkspaceContext.Provider>,
    )
    expect(screen.getByText(/as Manual/)).toBeTruthy()
  },
)

it.each([
  ['actions', 'Operations'],
  ['behaviors', 'Expected behaviors'],
  ['cases', 'Test Cases'],
] as const)('distinguishes direct edits and explicit reclassification for %s', (section, label) => {
  const { workspace, props } = proposal()
  const before = { key: 'entry', name: 'Before', origin: 'inferred' }
  const change = { kind: 'Changed' as const, section, key: before.key, before }
  const review = (origin: string) => (
    <WorkspaceContext.Provider value={workspace}>
      <Review {...props} changes={[{ ...change, after: { ...before, name: 'After', origin } }]} />
    </WorkspaceContext.Provider>
  )
  const { rerender } = render(review('inferred'))
  expect(screen.getByText('entry').closest('summary')?.textContent).toContain(label)
  expect(screen.getByText(/as Manual/)).toBeTruthy()
  rerender(review('approved'))
  expect(screen.queryByText(/as Manual/)).toBeNull()
})

it('keeps directional controls visible in JSON and round-trips their stored value', () => {
  const source = { name: 'entry\u202e' }
  expect(formatJson(source)).toContain('\\u202e')
  expect(JSON.parse(formatJson(source))).toEqual(source)
})

it('lets operators inspect changes before saving against the starting revision', async () => {
  const user = userEvent.setup()
  const { workspace, props } = proposal()
  render(
    <WorkspaceContext.Provider value={workspace}>
      <Review {...props} />
    </WorkspaceContext.Provider>,
  )
  await user.click(screen.getByText('Removed'))
  expect((await screen.findByText(/"role": "coordinator"/)).textContent).toContain('"key": "lead"')
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: 'Save revision' }))
  expect(workspace.saveDefinition).toHaveBeenCalledWith(props.proposed, 'Reviewed', 3)
  expect(props.close).toHaveBeenCalledOnce()
  expect(workspace.notice).toHaveBeenCalledWith('Definition saved as a new revision.')
})

it('keeps the review open and preserves the reason when the service rejects the revision', async () => {
  const user = userEvent.setup()
  const { workspace, props } = proposal()
  vi.mocked(workspace.saveDefinition).mockRejectedValueOnce(new Error('Unknown role'))
  render(
    <WorkspaceContext.Provider value={workspace}>
      <Review {...props} />
    </WorkspaceContext.Provider>,
  )
  await user.type(screen.getByLabelText('Reason for change'), ' by owner')
  await user.click(screen.getByRole('button', { name: 'Save revision' }))
  expect(screen.getByRole('alert').textContent).toContain('Unknown role')
  expect(screen.getByDisplayValue('Reviewed by owner')).toBeTruthy()
  expect(props.close).not.toHaveBeenCalled()
  expect(workspace.notice).not.toHaveBeenCalled()
})

it('requires an owner for inventory and prevents saving a stale proposal', async () => {
  const user = userEvent.setup()
  const { workspace, props } = proposal()
  props.proposed = parseDefinition('{"hosts":[{"key":"test"}]}', props.base.definition)
  props.changes = changesBetween(props.base.definition, props.proposed)
  const { rerender } = render(
    <WorkspaceContext.Provider value={workspace}>
      <Review {...props} />
    </WorkspaceContext.Provider>,
  )
  expect(screen.getByText(/Only owners can change/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Save revision' }))
  expect(workspace.saveDefinition).not.toHaveBeenCalled()
  const revised = fixture({ revision: 4 })
  rerender(
    <WorkspaceContext.Provider value={revised}>
      <Review {...props} />
    </WorkspaceContext.Provider>,
  )
  expect(screen.getByText(/The Target changed/)).toBeTruthy()
  await user.click(screen.getByRole('button', { name: 'Save revision' }))
  expect(revised.saveDefinition).not.toHaveBeenCalled()
})
