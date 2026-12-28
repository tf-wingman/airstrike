import { History } from 'lucide-react'
import { Button, Notice } from '../ui'
import { useWorkspace } from '../workspace'

export function HistoryControl({ onLoad }: { onLoad?: () => void }) {
  const { runs, hasOlderRuns, loadOlderRuns, loadingOlder, olderError, stale } = useWorkspace()
  if (!hasOlderRuns) return null
  return (
    <div className="toolbar">
      <span className="small-text muted" role="status">
        {runs.length} most recent runs loaded
      </span>
      <Button
        small
        icon={History}
        disabled={stale || loadingOlder}
        title={stale ? 'Reconnect to load history.' : undefined}
        onClick={() => {
          onLoad?.()
          void loadOlderRuns()
        }}
      >
        {loadingOlder ? 'Loading history…' : 'Load older runs'}
      </Button>
      {olderError && <Notice tone="danger">{olderError}</Notice>}
    </div>
  )
}
