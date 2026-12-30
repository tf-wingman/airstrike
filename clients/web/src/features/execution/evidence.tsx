import { useCallback, useEffect, useRef, useState } from 'react'
import { Download, Image, Logs } from 'lucide-react'
import type { Artifact, CheckResult, Job, Observation, Run } from '../../generated'
import { displayReason } from '../../terms'
import { Button, Notice, Status, duration, errorMessage, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import { terminal } from './controls'
import { saveFile } from './download'
import { LogViewer } from './logs'
import { observedValue, Output } from './output'
import './evidence.css'

const fileTypes = new Map([
  ['image/png', 'png'],
  ['image/jpeg', 'jpg'],
  ['image/webp', 'webp'],
  ['text/plain', 'txt'],
  ['application/json', 'json'],
  ['video/mp4', 'mp4'],
  ['video/webm', 'webm'],
])

function Attachment({ file, runId }: { file: Artifact; runId: string }) {
  const { api } = useWorkspace()
  const [preview, setPreview] = useState('')
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const request = useRef<AbortController | null>(null)
  const extension = fileTypes.get(file.media_type) ?? 'bin'
  useEffect(() => () => request.current?.abort(), [])
  useEffect(
    () => () => {
      if (preview) URL.revokeObjectURL(preview)
    },
    [preview],
  )

  async function get(show: boolean) {
    if (request.current) return
    const controller = new AbortController()
    request.current = controller
    setBusy(true)
    setFailure('')
    try {
      const data = await api.artifact(runId, file.id, controller.signal)
      if (controller.signal.aborted) return
      if (file.bytes !== data.size) throw new Error('File size differs from the evidence record.')
      const hash = await crypto.subtle.digest('SHA-256', await data.arrayBuffer())
      if (controller.signal.aborted) return
      const digest = Array.from(new Uint8Array(hash), (value) =>
        value.toString(16).padStart(2, '0'),
      ).join('')
      if (digest !== file.digest) throw new Error('File digest differs from the evidence record.')
      // Only known bitmap formats are embedded. Never use an untrusted file
      // name, response MIME type or HTML content to open a document here.
      if (show) setPreview(URL.createObjectURL(new Blob([data], { type: file.media_type })))
      else saveFile(data, 'airstrike-' + file.id + '.' + extension)
    } catch (error) {
      if (!controller.signal.aborted) setFailure(errorMessage(error))
    } finally {
      request.current = null
      if (!controller.signal.aborted) setBusy(false)
    }
  }

  return (
    <div className="execution-file">
      <div className="toolbar">
        <strong>
          <Output text={file.name} />
        </strong>
        <span className="muted">
          {file.media_type} · {file.bytes.toLocaleString()} bytes
        </span>
        {['png', 'jpg', 'webp'].includes(extension) && (
          <Button
            small
            icon={Image}
            disabled={busy}
            onClick={() => (preview ? setPreview('') : void get(true))}
          >
            {preview ? 'Hide image' : 'View image'}
          </Button>
        )}
        <Button small icon={Download} busy={busy} onClick={() => void get(false)}>
          Download
        </Button>
      </div>
      <div className="small-text muted">
        Digest <code>{file.digest || 'Unavailable'}</code>
      </div>
      {failure && <Notice tone="danger">{failure}</Notice>}
      {preview && (
        <img
          src={preview}
          alt={file.name}
          onError={() => {
            setPreview('')
            setFailure('This image could not be displayed.')
          }}
        />
      )}
    </div>
  )
}

export function RunLogs({
  run,
  job,
  attemptId,
  step,
  compact,
}: {
  run: Run
  job?: Job
  attemptId?: string
  step?: string
  compact?: boolean
}) {
  const { api, target } = useWorkspace()
  const read = useCallback(
    async (after: number, limit: number, signal: AbortSignal) => {
      if (run.target_id !== target.id) throw new Error('This run belongs to another Target.')
      const page = await api.logs(
        run.id,
        { job_id: job?.id, attempt_id: attemptId, after, limit },
        signal,
      )
      if (
        page.entries.some(
          (entry) =>
            entry.run_id !== run.id ||
            (job?.id && entry.job_id !== job.id) ||
            (attemptId && entry.attempt_id !== attemptId),
        )
      )
        throw new Error('Log entries did not match the requested run, job or attempt.')
      return page
    },
    [api, target.id, run.target_id, run.id, job?.id, attemptId],
  )
  const attempt = job?.trials
    .flatMap((trial) => trial.attempts)
    .find((item) => item.id === attemptId)
  const live = !terminal(attempt?.status ?? job?.status ?? run.status)
  return (
    <LogViewer
      key={[target.id, run.id, job?.id, attemptId, step].join('/')}
      read={read}
      live={live}
      initialStep={step}
      compact={compact}
    />
  )
}

export function Check({ result, run, job }: { result: CheckResult; run: Run; job?: Job }) {
  const [logs, setLogs] = useState(false)
  const behavior = run.plan.definition.behaviors.find((item) => item.key === result.behavior)
  return (
    <div className="execution-check">
      <div className="toolbar">
        <Status status={result.verdict} />
        <strong>{behavior?.name || result.behavior}</strong>
        {behavior?.origin === 'inferred' && <span className="muted">Inferred expectation</span>}
        {result.provisional && <Status status="warning" label="Provisional" />}
        {job && result.attempt_id && (
          <Button
            icon={Logs}
            small
            variant="quiet"
            aria-expanded={logs}
            onClick={() => setLogs(!logs)}
          >
            {logs ? 'Hide step logs' : 'Step logs'}
          </Button>
        )}
      </div>
      {result.reason && (
        <p>
          <Output text={displayReason(result.reason)} />
        </p>
      )}
      <dl className="execution-values">
        <dt>Expected</dt>
        <dd>
          <pre>
            <Output text={result.expected || '—'} />
          </pre>
        </dd>
        <dt>Observed</dt>
        <dd>
          <pre>
            <Output text={observedValue(result, behavior?.check)} />
          </pre>
        </dd>
      </dl>
      {logs && job && result.attempt_id && (
        <RunLogs run={run} job={job} attemptId={result.attempt_id} step={result.step} />
      )}
    </div>
  )
}

export function Evidence({
  observation,
  runId,
  technicalOnly = false,
}: {
  observation: Observation
  runId: string
  technicalOnly?: boolean
}) {
  const { exit_code, http_status, message, stdout, stderr, data, files, grades } = observation
  return (
    <div className="execution-evidence">
      <div className="toolbar muted small-text">
        <Status status={observation.state} />
        <time dateTime={observation.observed_at}>{timestamp(observation.observed_at)}</time>
        <span>{duration(observation.duration_ms)}</span>
        {exit_code !== null && <span>Exit {exit_code}</span>}
        {http_status !== null && <span>HTTP {http_status}</span>}
      </div>
      {message && (
        <p>
          <Output text={message} />
        </p>
      )}
      {!technicalOnly &&
        grades.map((grade, index) => (
          <div key={index} className="execution-grade">
            <div className="toolbar">
              <Status status={grade.verdict} />
              <strong>{grade.behavior}</strong>
              <span className="muted">
                Judge {grade.agent} · {grade.model} {grade.effort}
              </span>
              {grade.provisional && <Status status="warning" label="Provisional" />}
            </div>
            <p>
              <Output text={grade.reason} />
            </p>
            {grade.citations.length > 0 && (
              <pre>
                <Output text={grade.citations.join('\n')} />
              </pre>
            )}
          </div>
        ))}
      {Object.entries({
        'Standard output': technicalOnly ? '' : stdout,
        'Standard error': stderr,
        'Structured data': technicalOnly || data === null ? '' : JSON.stringify(data, null, 2),
      }).map(
        ([label, text]) =>
          text && (
            <details key={label}>
              <summary>{label}</summary>
              <pre tabIndex={0}>
                <Output text={text} />
              </pre>
            </details>
          ),
      )}
      {files.map((file) => (
        <Attachment key={file.id} file={file} runId={runId} />
      ))}
    </div>
  )
}
