import { useEffect, useRef, useState } from 'react'
import {
  ListRestart,
  Pause,
  Play,
  RotateCw,
  SkipForward,
  Square,
  SlidersHorizontal,
} from 'lucide-react'
import type { CommandKind, Job, Run, State } from '../../generated'
import { Button, Dialog, Notice, Status, errorMessage, humanize, shortId } from '../../ui'
import { useWorkspace } from '../../workspace'
import './controls.css'

const icons = {
  start: Play,
  stop: Pause,
  resume: SkipForward,
  abort: Square,
  retry: RotateCw,
  rerun: ListRestart,
}
const commands = Object.keys(icons) as CommandKind[]

export function terminal(status: State) {
  return ['blocked', 'error', 'finished', 'aborted'].includes(status)
}

interface Props {
  run: Run
  job?: Job
  onUpdate: (run: Run) => void
  stale: boolean
}

function describe(command: CommandKind, run: Run, job?: Job) {
  const subject = job ? 'job' : 'run'
  switch (command) {
    case 'start':
      return 'Queue this stopped job after verifying its environment.'
    case 'stop':
      return job
        ? 'Pause at a safe boundary. Resuming the whole run leaves this job paused.'
        : 'Pause at a safe boundary. You can resume later.'
    case 'resume':
      if (!job && run.jobs.some((item) => item.held && !item.cutoff))
        return 'Resume remaining work. Jobs paused individually will stay stopped.'
      return 'Verify the environment and continue remaining work.'
    case 'abort':
      return 'End this ' + subject + ' permanently and initiate cleanup. Keep all partial results.'
    case 'retry':
      return job
        ? 'Start a linked run for this job and its prerequisites. Keep the original evidence and verdict.'
        : 'Start a linked run for the original scope. Keep the original evidence and verdict.'
    case 'rerun':
      return (
        'Test this ' + subject + ' again in a new linked run. This can repeat external effects.'
      )
  }
}

function unavailable(command: CommandKind, run: Run, job: Job | undefined, changed: boolean) {
  const state = job?.status ?? run.status
  const ended = terminal(state)
  const paused = run.status === 'stopping' || run.status === 'stopped'
  const outdated = 'The Target definition changed. Preview a new run.'
  if (job && run.status === 'aborting') return 'The run is aborting.'
  if (job?.cutoff && (command === 'start' || command === 'resume'))
    return 'This job reached a permanent cutoff.'
  if (job && paused && command !== 'abort') return 'Resume the run first.'
  if (job?.quarantined && ['start', 'resume', 'retry', 'rerun'].includes(command)) {
    return 'Resolve the quarantine before dispatching new work.'
  }
  switch (command) {
    case 'start':
      return state === 'stopped' ? '' : 'Start is available for a stopped job.'
    case 'stop':
      return state === 'queued' || state === 'running'
        ? ''
        : 'Only queued or running work can stop.'
    case 'resume':
      return state === 'stopped' ? '' : 'Only stopped work can resume.'
    case 'abort':
      return ended || state === 'aborting' ? 'Work has ended or is already aborting.' : ''
    case 'retry':
      if (!ended) return 'Wait until work ends before retrying.'
      return changed ? outdated : ''
    case 'rerun':
      if (!ended) return 'Wait until work ends before rerunning.'
      return changed ? outdated : ''
  }
}

export function Controls({ run, job, onUpdate, stale }: Props) {
  const { api, refresh, navigate, notice, canWrite, target } = useWorkspace()
  const [expanded, setExpanded] = useState(false)
  const [pending, setPending] = useState<{ command: CommandKind; revision: number }>()
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const request = useRef<AbortController | null>(null)
  useEffect(() => () => request.current?.abort(), [])

  const subject = job ? 'job' : 'run'
  const state = job?.status ?? run.status
  const changed = run.plan.revision !== target.revision
  const blocked = stale
    ? 'Refresh the run before sending commands.'
    : target.archived
      ? 'An owner must restore this archived Target before work can resume.'
      : !canWrite
        ? 'Operator access is required.'
        : ''
  const actions = commands
    .filter((command) => job || command !== 'start')
    .map((command) => ({
      command,
      reason: blocked || unavailable(command, run, job, changed),
      description: describe(command, run, job),
      title: !job && command === 'rerun' ? 'Run again' : humanize(command) + ' ' + subject,
    }))
  const current = actions.find(({ command }) => command === pending?.command)
  const primary = actions.find(
    ({ command, reason }) =>
      !reason && ['stop', 'resume', job ? 'retry' : 'rerun'].includes(command),
  )
  const staleConfirmation = pending && pending.revision !== run.revision

  function choose(command: CommandKind) {
    setFailure('')
    setExpanded(false)
    setPending({ command, revision: run.revision })
  }

  async function submit() {
    if (!pending || !current || current.reason || staleConfirmation || request.current) return
    const controller = new AbortController()
    request.current = controller
    setBusy(true)
    const { signal } = controller
    try {
      const updated = await api.control(
        run.id,
        {
          revision: pending.revision,
          job_id: job?.id ?? null,
          command: pending.command,
        },
        signal,
      )
      if (signal.aborted) return
      setPending(undefined)
      if (updated.id !== run.id) {
        navigate('runs', updated.id)
        notice('Opened linked run ' + shortId(updated.id) + '.', 'success')
      } else {
        onUpdate(updated)
        notice(current.title + ' accepted.', 'success')
      }
    } catch (error) {
      if (signal.aborted) return
      setPending(undefined)
      setFailure(errorMessage(error))
    } finally {
      if (!signal.aborted) {
        try {
          await refresh()
        } catch {
          if (!signal.aborted)
            setFailure('Refresh failed. Check the run before sending another command.')
        }
      }
      request.current = null
      if (!signal.aborted) setBusy(false)
    }
  }

  return (
    <>
      <div className="toolbar" role="group" aria-label={humanize(subject) + ' controls'}>
        {primary && (
          <Button icon={icons[primary.command]} busy={busy} onClick={() => choose(primary.command)}>
            {primary.title}
          </Button>
        )}
        <Button icon={SlidersHorizontal} disabled={busy} onClick={() => setExpanded(true)}>
          {humanize(subject)} controls
        </Button>
      </div>
      {failure && <Notice tone="danger">{failure}</Notice>}
      {expanded && (
        <Dialog
          title={humanize(subject) + ' controls'}
          onClose={() => setExpanded(false)}
          description={
            <span className="toolbar">
              {target.name} · {subject} {shortId(job?.id ?? run.id)} <Status status={state} />
            </span>
          }
        >
          {blocked && <Notice tone="warning">{blocked}</Notice>}
          {actions.map(({ command, reason, description, title }) => (
            <div className="execution-control" key={command}>
              <Button
                icon={icons[command]}
                disabled={!!reason}
                title={reason || description}
                onClick={() => choose(command)}
              >
                {title}
              </Button>
              <div className="muted">{blocked ? description : reason || description}</div>
            </div>
          ))}
        </Dialog>
      )}
      {current && (
        <Dialog
          busy={busy}
          title={current.title + '?'}
          onClose={() => setPending(undefined)}
          description={
            target.name +
            ' · run ' +
            shortId(run.id) +
            (job ? ' · job ' + shortId(job.id) : ' · all jobs')
          }
          footer={
            <>
              <Button disabled={busy} onClick={() => setPending(undefined)}>
                Cancel
              </Button>
              <Button
                icon={icons[current.command]}
                variant={current.command === 'abort' ? 'danger' : 'primary'}
                busy={busy}
                disabled={!!current.reason || !!staleConfirmation}
                onClick={submit}
              >
                {current.title}
              </Button>
            </>
          }
        >
          <div className="stack">
            <p>{current.description}</p>
            {staleConfirmation ? (
              <Notice tone="warning">
                The run changed. Close this dialog and review the current state first.
              </Notice>
            ) : (
              current.reason && <Notice tone="warning">{current.reason}</Notice>
            )}
          </div>
        </Dialog>
      )}
    </>
  )
}
