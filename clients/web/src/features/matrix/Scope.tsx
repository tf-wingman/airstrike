import { useEffect, useState } from 'react'
import { SlidersHorizontal } from 'lucide-react'
import type { LaunchScope, Plan } from '../../generated'
import { Button, Dialog, errorMessage } from '../../ui'
import { useWorkspace } from '../../workspace'
import { Selection } from '../resources/editor'
import { Filters } from './Editor'
import { isMatrixKey, readSelection, type Selection as CellSelection } from './projection'

type Scope = Pick<LaunchScope, 'when' | 'cases' | 'behaviors'>
type MatrixLink = { matrix?: string; scope?: Scope; selection?: CellSelection }

function strings(value: unknown) {
  return Array.isArray(value) && value.every((item) => typeof item === 'string')
}

export function readLink(value?: string): MatrixLink | null {
  if (!value) return {}
  if (!value.startsWith('{')) return { selection: { behavior: value } }
  try {
    const { matrix, scope, action, behavior } = JSON.parse(value)
    if (matrix !== undefined) {
      if (!isMatrixKey(matrix) || scope !== undefined) return null
      if (action === undefined && behavior === undefined) return { matrix }
    }
    if (scope !== undefined) {
      if (
        !scope ||
        !strings(scope.cases) ||
        !strings(scope.behaviors) ||
        !scope.when ||
        typeof scope.when !== 'object' ||
        Array.isArray(scope.when) ||
        !Object.values(scope.when).every(strings)
      )
        return null
      if (action === undefined && behavior === undefined) return { scope }
    }
    const selection = readSelection(value)
    return selection ? { matrix, selection, scope } : null
  } catch {
    return null
  }
}

export function usePreview(
  enabled: boolean,
  { scope, matrix }: Pick<MatrixLink, 'scope' | 'matrix'>,
) {
  const { api, target, revision } = useWorkspace()
  const [retry, setRetry] = useState(0)
  const [result, setResult] = useState<{
    key: string
    plan?: Plan
    error?: string
  }>()
  const selection = JSON.stringify({
    campaign: '',
    host: '',
    cases: scope?.cases ?? [],
    behaviors: scope?.behaviors ?? [],
    when: scope?.when ?? {},
    policy: 'exhaustive',
    seed: 0,
    matrix,
  } satisfies LaunchScope)
  const key = JSON.stringify([target.id, revision, selection])
  useEffect(() => {
    if (!enabled) return
    const controller = new AbortController()
    async function read() {
      try {
        const plan = await api.preview(JSON.parse(selection), controller.signal)
        if (plan.target_id !== target.id || plan.revision !== revision)
          throw new Error('This target changed. Refresh to inspect the latest matrix.')
        if ((plan.scope.matrix || undefined) !== matrix)
          throw new Error('The preview did not match this matrix. Refresh to try again.')
        if (!controller.signal.aborted) setResult({ key, plan })
      } catch (error) {
        if (!controller.signal.aborted) setResult({ key, error: errorMessage(error) })
      }
    }
    void read()
    return () => controller.abort()
  }, [api, target.id, revision, enabled, retry, key, selection, matrix])
  const current = enabled && result?.key === key ? result : undefined
  return {
    plan: current?.plan,
    error: current?.error,
    reload: () => {
      setResult(undefined)
      setRetry((n) => n + 1)
    },
  }
}

export function ScopeButton({ scope }: { scope?: Scope }) {
  const { snapshot, navigate } = useWorkspace()
  const [draft, setDraft] = useState<Scope>()
  const { definition } = snapshot
  function apply(next?: Scope) {
    const active =
      next && (next.cases.length || next.behaviors.length || Object.keys(next.when).length)
    navigate('matrix', undefined, active ? JSON.stringify({ scope: next }) : undefined)
    setDraft(undefined)
  }
  return (
    <>
      <Button
        icon={SlidersHorizontal}
        onClick={() => setDraft(scope ?? { cases: [], behaviors: [], when: {} })}
      >
        {scope ? 'Edit scope' : 'Scope'}
      </Button>
      {scope && (
        <Button variant="quiet" onClick={() => apply()}>
          Clear scope
        </Button>
      )}
      {draft && (
        <Dialog
          wide
          title="Working matrix scope"
          description="Narrow the preview without changing any rules. Clear a filter to include every value."
          onClose={() => setDraft(undefined)}
          footer={
            <>
              <Button
                variant="quiet"
                onClick={() => setDraft({ cases: [], behaviors: [], when: {} })}
              >
                Clear filters
              </Button>
              <Button onClick={() => setDraft(undefined)}>Cancel</Button>
              <Button variant="primary" onClick={() => apply(draft)}>
                Apply scope
              </Button>
            </>
          }
        >
          <div className="stack inventory-form">
            <Filters
              definition={definition}
              value={draft.when}
              onChange={(when) => setDraft({ ...draft, when })}
            />
            <div className="inventory-fields">
              <Selection
                label="Cases"
                items={definition.cases.filter((item) => !item.disabled)}
                selected={draft.cases}
                onChange={(cases) => setDraft({ ...draft, cases })}
                all="All enabled cases"
                empty="No enabled cases"
              />
              <Selection
                label="Behaviors"
                items={definition.behaviors}
                selected={draft.behaviors}
                onChange={(behaviors) => setDraft({ ...draft, behaviors })}
                all="All behaviors"
                empty="No behaviors"
              />
            </div>
          </div>
        </Dialog>
      )}
    </>
  )
}
