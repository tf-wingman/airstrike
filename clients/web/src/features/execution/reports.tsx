import { useEffect, useRef, useState } from 'react'
import { Download, RotateCcw } from 'lucide-react'
import type { Assessment, Run } from '../../generated'
import { Button, Dialog, Field, Notice, Status, errorMessage, shortId } from '../../ui'
import { useWorkspace } from '../../workspace'
import { saveFile } from './download'
import { Breakdown } from './summary'

const formats = {
  text: { name: 'Plain text', ext: 'txt', type: 'text/plain' },
  html: { name: 'HTML', ext: 'html', type: 'text/html' },
  json: { name: 'JSON', ext: 'json', type: 'application/json' },
}

export function ReportTools({ run, stale }: { run: Run; stale: boolean }) {
  const { api, notice } = useWorkspace()
  const [mode, setMode] = useState<'export' | 'replay'>()
  const [format, setFormat] = useState<keyof typeof formats>('text')
  const [receipt, setReceipt] = useState<Assessment>()
  const [problem, setProblem] = useState('')
  const [busy, setBusy] = useState(false)
  const request = useRef<AbortController | null>(null)
  useEffect(() => () => request.current?.abort(), [])

  function close() {
    request.current?.abort()
    request.current = null
    setMode(undefined)
    setBusy(false)
    setReceipt(undefined)
    setProblem('')
  }

  async function submit(operation: 'export' | 'replay') {
    if (request.current || stale) return
    const controller = new AbortController()
    request.current = controller
    setMode(operation)
    setBusy(true)
    setProblem('')
    setReceipt(undefined)
    const { signal } = controller
    try {
      if (operation === 'replay') {
        const replayed = await api.replay(run.id, signal)
        if (!signal.aborted) setReceipt(replayed)
      } else {
        const body = await api.report(run.id, format, signal)
        if (signal.aborted) return
        const { ext, type } = formats[format]
        saveFile(
          new Blob([body], { type: type + ';charset=utf-8' }),
          'airstrike-' + run.id + '.' + ext,
        )
        notice('Report download started.', 'success')
        setMode(undefined)
      }
    } catch (error) {
      if (!signal.aborted) setProblem(errorMessage(error))
    } finally {
      if (!signal.aborted) {
        setBusy(false)
        request.current = null
      }
    }
  }

  const unavailable = stale ? 'Refresh this run first.' : undefined
  return (
    <>
      <Button
        icon={RotateCcw}
        disabled={stale}
        title={unavailable || 'Verify the recorded assessment without running tests'}
        onClick={() => void submit('replay')}
      >
        Replay
      </Button>
      <Button
        icon={Download}
        variant="primary"
        disabled={stale}
        title={unavailable}
        onClick={() => setMode('export')}
      >
        Export
      </Button>
      {mode === 'export' && (
        <Dialog
          title="Export report"
          onClose={close}
          description={'Full report for run ' + shortId(run.id)}
          footer={
            <>
              <Button onClick={close}>Cancel</Button>
              <Button
                icon={Download}
                variant="primary"
                busy={busy}
                disabled={stale}
                onClick={() => void submit('export')}
              >
                Download report
              </Button>
            </>
          }
        >
          <div className="stack">
            <Field
              label="File format"
              hint="The report includes all recorded decisions for this run. Table filters and comparisons stay in this view."
            >
              <select
                disabled={busy}
                value={format}
                onChange={(event) => setFormat(event.target.value as keyof typeof formats)}
              >
                {Object.entries(formats).map(([key, value]) => (
                  <option key={key} value={key}>
                    {value.name} (.{value.ext})
                  </option>
                ))}
              </select>
            </Field>
            {problem && <Notice tone="danger">{problem}</Notice>}
            {stale && <Notice tone="warning">{unavailable}</Notice>}
          </div>
        </Dialog>
      )}
      {mode === 'replay' && (
        <Dialog
          title="Replay decisions"
          description={'Run ' + shortId(run.id)}
          onClose={close}
          footer={
            <>
              {problem && (
                <Button disabled={stale} onClick={() => void submit('replay')}>
                  Retry replay
                </Button>
              )}
              <Button onClick={close}>{busy ? 'Cancel' : 'Done'}</Button>
            </>
          }
        >
          <div className="stack">
            <p>
              Replay uses frozen observations and the recorded evaluator. No tests or Agent calls
              run.
            </p>
            {busy && <p role="status">Verifying the recorded assessment…</p>}
            {problem && <Notice tone="danger">{problem}</Notice>}
            {receipt && (
              <>
                {receipt.digest === run.assessment.digest &&
                receipt.evaluator === run.assessment.evaluator ? (
                  <Notice tone="success">Replay matches the displayed assessment.</Notice>
                ) : (
                  <Notice tone="warning">
                    The replay differs from this snapshot. Refresh the run and verify the revision.
                  </Notice>
                )}
                <div className="toolbar">
                  {receipt.coverage.selected > 0 && <Status status={receipt.verdict} />}
                  {receipt.evaluator}
                </div>
                <Breakdown counts={receipt.counts} />
                <div className="small-text muted">
                  Replayed digest <code>{receipt.digest}</code>
                </div>
              </>
            )}
          </div>
        </Dialog>
      )}
    </>
  )
}
