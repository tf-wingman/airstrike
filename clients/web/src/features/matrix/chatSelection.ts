import type { ChatView, SpecMatrix } from '../../generated'

export type MatrixSource = Pick<ChatView, 'target_id' | 'revision' | 'run_id' | 'dirty'>

// Always take the original decision and all dimensions from the saved row.
// Neither the visible labels nor the current filter can uniquely identify it.
export function matrixSelection(
  source: MatrixSource,
  saved: SpecMatrix,
  index: number,
  column = '',
): ChatView {
  const { config, cells } = saved.variants[index]
  return {
    ...source,
    page: 'matrix',
    kind: column ? 'cell' : 'row',
    key: saved.key,
    config,
    column,
    from: cells[column],
  }
}
