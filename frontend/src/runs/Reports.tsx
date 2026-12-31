import { useEffect, useState } from 'react'
import { message } from '../api'
import { active, type Run } from './run'
import './reports.css'

interface Props { run: Run; path: string }

function versionPath(version: number, file: string) {
  return version > 1 ? 'v' + version + '/' + file : file
}

/** Use the exact report version so a later retry cannot change an open link. */
export function Files({ run, path, version = run.generation }: Props & { version?: number }) {
  if (!run.files.length) return <span className="muted">{active(run) ? 'Pending' : 'No files'}</span>
  return <div className="run-files">{['summary', 'report', 'log'].map(name => {
    const files = run.files.filter(file => file === name + '.md' || file === name + '.html')
    if (!files.length) return null
    const label = name[0].toUpperCase() + name.slice(1)
    return <span key={name}>{label}
      {files.map(file => {
        const html = file.endsWith('.html')
        const key = versionPath(version, file)
        return run.unavailable?.includes(key) ? <span key={file}>{file} unavailable</span> :
          <a key={file} href={path + '/files/' + key} aria-label={label + (html ? ' HTML' : ' Markdown')}
            download={html ? undefined : file} target={html ? '_blank' : undefined} rel="noopener noreferrer">{html ? 'HTML' : 'MD'}</a>
      })}
    </span>
  })}</div>
}

function EventLog({ url }: { url: string }) {
  const [error, setError] = useState('')
  const [log, setLog] = useState<string>()
  useEffect(() => {
    const controller = new AbortController()
    const { signal } = controller
    fetch(url, { signal, redirect: 'error' })
      .then(response => {
        if (!response.ok) throw new Error('Event log unavailable (HTTP ' + response.status + ').')
        return response.text()
      })
      .then(text => { if (!signal.aborted) setLog(text) })
      .catch(reason => { if (!signal.aborted) setError(message(reason)) })
    return () => controller.abort()
  }, [url])
  if (error) return <p className="error" role="alert">{error}</p>
  if (log === undefined) return <p role="status">Loading event log…</p>
  return <pre className="run-log panel" data-private tabIndex={0} aria-label="Event log">{log || 'Empty log'}</pre>
}

export function Reports({ run, path }: Props) {
  const [version, setVersion] = useState(run.generation)
  const [open, setOpen] = useState(false)
  return <section className="run-reports">
    <div className="row">
      {run.generation > 1 && <label className="row">Report files
        <select value={version} onChange={event => setVersion(Number(event.target.value))}>
          {Array.from({ length: run.generation }, (_, index) => run.generation - index).map(number =>
            <option key={number} value={number}>Version {number}{number === run.generation && ' · Latest'}</option>)}
        </select>
      </label>}
      <Files run={run} path={path} version={version} />
      {run.files.includes('log.md') && <button className="small" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? 'Hide event log' : 'View event log'}
      </button>}
    </div>
    {version !== run.generation && <p>These files are from version {version}. The results on this page show version {run.generation}.</p>}
    {open && <EventLog key={version} url={path + '/files/' + versionPath(version, 'log.md')} />}
  </section>
}
