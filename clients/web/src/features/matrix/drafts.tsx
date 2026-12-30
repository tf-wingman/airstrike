import { createContext, useContext, useEffect, useState, type ReactNode } from 'react'
import type { Definition, MatrixCellEdit, SpecMatrix } from '../../generated'

export type MatrixDraft = {
  base: SpecMatrix
  next: SpecMatrix
  revision: number
  definition: Definition
  expectations?: MatrixCellEdit[]
}
type Drafts = Map<string, Map<string, MatrixDraft>>
function useStore() {
  return useState<Drafts>(() => new Map())
}
const DraftContext = createContext<ReturnType<typeof useStore> | null>(null)

// Keep drafts inside the authenticated session. Hash navigation (including
// Back and switching Targets) leaves this provider mounted. Signing out
// discards the in-memory definitions without writing them to browser storage.
export function MatrixDrafts({ children }: { children: ReactNode }) {
  const store = useStore()
  const dirty = store[0].size > 0
  useEffect(() => {
    if (!dirty) return
    const warn = (event: BeforeUnloadEvent) => {
      event.preventDefault()
      event.returnValue = true
    }
    window.addEventListener('beforeunload', warn)
    return () => window.removeEventListener('beforeunload', warn)
  }, [dirty])
  return <DraftContext.Provider value={store}>{children}</DraftContext.Provider>
}

export function useMatrixDrafts(targetId: string) {
  const local = useStore()
  const [all, setAll] = useContext(DraftContext) ?? local
  const drafts = all.get(targetId)
  return {
    latest: drafts && [...drafts.values()].at(-1),
    get: (key: string) => drafts?.get(key),
    update(key: string, draft?: MatrixDraft) {
      setAll((previous) => {
        const current = previous.get(targetId)
        // A save can complete after the user has started a new edit.
        if (current?.get(key) !== drafts?.get(key)) return previous
        const next = new Map(previous)
        const group = new Map(current)
        group.delete(key)
        if (draft) group.set(key, draft)
        if (group.size) next.set(targetId, group)
        else next.delete(targetId)
        return next
      })
    },
  }
}
