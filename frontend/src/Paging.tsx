import { ChevronLeft, ChevronRight } from 'lucide-react'

const size = 30

export function pageOf(index: number) {
  return Math.max(0, Math.floor(index / size))
}

export function pageRows<T>(items: T[], page: number) {
  const last = pageOf(items.length - 1)
  const index = Math.min(page, last)
  const start = index * size
  return { index, last, start, total: items.length, rows: items.slice(start, start + size) }
}

interface Props {
  label: string
  page: ReturnType<typeof pageRows>
  onChange: (page: number) => void
  disabled?: boolean
}

export function Paging({ label, page, onChange, disabled }: Props) {
  if (!page.last) return null
  return <div className="row">
    <button type="button" className="small" aria-label={'Previous ' + label}
      disabled={disabled || !page.index} onClick={() => onChange(page.index - 1)}>
      <ChevronLeft aria-hidden /> Previous
    </button>
    <span className="muted" role="status">{page.start + 1}–{page.start + page.rows.length} of {page.total}</span>
    <button type="button" className="small" aria-label={'Next ' + label}
      disabled={disabled || page.index === page.last} onClick={() => onChange(page.index + 1)}>
      Next <ChevronRight aria-hidden />
    </button>
  </div>
}
