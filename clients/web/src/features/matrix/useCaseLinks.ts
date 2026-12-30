import { useEffect, useMemo, useState } from 'react'
import type { Definition, ProductCaseLink } from '../../generated'
import { useWorkspace } from '../../workspace'
import { errorMessage } from '../../ui'
import { caseMatrixIndex } from './case-link'

type Result = { key: string; links?: ProductCaseLink[]; error?: string }

// Concrete execution links need just the selected coordinate. Definition
// links use the Rust index across the whole product, independent of grid pages.
export function useCaseLinks(
  definition: Definition,
  revision: number,
  matrix = '',
  test = '',
  exact = false,
) {
  const { api, target } = useWorkspace()
  const enabled =
    !exact &&
    definition.cases.length > 0 &&
    definition.matrices?.some((m) => m.product && (!matrix || m.key === matrix))
  const key = JSON.stringify([target.id, revision, matrix, test])
  const [result, setResult] = useState<Result>()
  const active = enabled && result?.key === key ? result : undefined
  useEffect(() => {
    if (!enabled) return
    const controller = new AbortController()
    const { signal } = controller
    async function load() {
      try {
        let offset = 0
        const links: ProductCaseLink[] = []
        let bytes = 0
        for (let pages = 0; !signal.aborted; pages++) {
          const page = await api.productCases({ revision, matrix, case: test, offset }, signal)
          if (signal.aborted) return
          if (
            page.revision !== revision ||
            page.offset !== offset ||
            (page.next_offset !== undefined &&
              (!Number.isSafeInteger(page.next_offset) || page.next_offset <= offset))
          )
            throw new Error('Matrix links changed. Reload the page.')
          bytes += JSON.stringify(page.links).length
          if (bytes > 16 * 1024 * 1024 || pages >= 64)
            throw new Error('Too many links to display together. Open one matrix or test case.')
          links.push(...page.links)
          if (page.next_offset === undefined) {
            setResult({ key, links })
            return
          }
          offset = page.next_offset
        }
      } catch (error) {
        if (!signal.aborted) setResult({ key, error: errorMessage(error) })
      }
    }
    void load()
    return () => controller.abort()
  }, [api, key, enabled, revision, matrix, test])
  const lookup = useMemo(() => caseMatrixIndex(definition, active?.links), [definition, active])
  return { lookup, loading: !!enabled && !active, error: active?.error }
}
