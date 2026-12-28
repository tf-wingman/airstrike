import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { ArrowRight, Eye, EyeOff, LoaderCircle, Server } from 'lucide-react'
import { Api } from '../api'
import { deployment, sessionToken } from '../connection'
import type { Catalog, Me } from '../generated'
import { Button, Empty, IconButton, Notice, errorMessage } from '../ui'
import { Brand, ThemeButton } from './appearance'
import './session.css'

export type Session = {
  api: Api
  me: Me
  catalog: Catalog
  signOut: () => void
}

export function Loading({ label }: { label: string }) {
  return (
    <div className="loading-view muted" role="status">
      <LoaderCircle size={18} className="spin" aria-hidden />
      {label}
    </div>
  )
}

export function SessionGate({ children }: { children: (session: Session) => ReactNode }) {
  const [session, setSession] = useState<Session>()
  const [attempt, setAttempt] = useState(0)
  const [origin, setOrigin] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const connected = useRef<Api | null>(null)

  const connect = useCallback(async (server: string, token: string) => {
    setError('')
    setBusy(true)
    connected.current?.close()
    const disconnect = (message = '') => {
      if (connected.current !== api) return
      connected.current = null
      api.close()
      sessionToken(server, null)
      setSession(undefined)
      setBusy(false)
      setError(message)
      if (!message) location.hash = '#/targets'
    }
    const api = new Api(server, token, () =>
      disconnect('The server rejected this token. Enter a valid access token.'),
    )
    connected.current = api
    try {
      const [me, catalog] = await Promise.all([api.me(), api.catalog()])
      if (connected.current !== api) return
      sessionToken(server, token)
      setSession({ api, me, catalog, signOut: () => disconnect() })
      setBusy(false)
    } catch (reason) {
      disconnect(errorMessage(reason))
    }
  }, [])

  useEffect(() => {
    let active = true
    setError('')
    deployment()
      .then((server) => {
        if (!active) return
        setOrigin(server)
        const token = sessionToken(server)
        if (token) void connect(server, token)
      })
      .catch((reason) => {
        if (active) setError(errorMessage(reason))
      })
    return () => {
      active = false
      connected.current?.close()
      connected.current = null
    }
  }, [attempt, connect])

  if (session) return children(session)
  if (!origin) {
    return error ? (
      <Empty
        title="Could not load the server configuration"
        description={error}
        action={<Button onClick={() => setAttempt((value) => value + 1)}>Try again</Button>}
      />
    ) : (
      <Loading label="Loading server settings" />
    )
  }
  if (busy && sessionToken(origin)) return <Loading label="Connecting to AirStrike" />
  return (
    <SignIn
      origin={origin}
      onSubmit={(token) => void connect(origin, token)}
      busy={busy}
      error={error}
    />
  )
}

function SignIn({
  origin,
  onSubmit,
  busy,
  error,
}: {
  origin: string
  onSubmit: (token: string) => void
  busy: boolean
  error: string
}) {
  const [show, setShow] = useState(false)
  const [token, setToken] = useState('')
  return (
    <main className="sign-in">
      <div className="sign-in-panel">
        <header className="spread">
          <Brand />
          <ThemeButton compact />
        </header>
        <form
          onSubmit={(event) => {
            event.preventDefault()
            if (token.trim() && !busy) onSubmit(token.trim())
          }}
        >
          <h1>Connect to AirStrike</h1>
          <p className="muted">Enter your server access token to open your Targets.</p>
          <div className="row sign-in-server">
            <Server size={16} aria-hidden />
            <span className="mono">{origin}</span>
          </div>
          <label className="field-label" htmlFor="token">
            Access token
          </label>
          <div className="token-field">
            <input
              type={show ? 'text' : 'password'}
              id="token"
              placeholder="Paste your access token"
              autoFocus
              required
              autoComplete="off"
              autoCapitalize="off"
              spellCheck={false}
              disabled={busy}
              value={token}
              onChange={(event) => setToken(event.target.value)}
            />
            <IconButton
              label={show ? 'Hide token' : 'Show token'}
              icon={show ? EyeOff : Eye}
              onClick={() => setShow(!show)}
            />
          </div>
          {error && <Notice tone="danger">{error}</Notice>}
          <Button type="submit" variant="primary" busy={busy} disabled={!token.trim()}>
            {busy ? 'Connecting…' : 'Open workspace'}
            {!busy && <ArrowRight size={17} aria-hidden />}
          </Button>
          <p className="muted small-text">Your token stays in this tab for this session.</p>
        </form>
      </div>
      <FlightPattern />
    </main>
  )
}

function FlightPattern() {
  return (
    <svg
      className="flight-pattern"
      aria-hidden
      viewBox="0 0 720 920"
      preserveAspectRatio="xMidYMid slice"
    >
      <defs>
        <pattern id="guides" width="32" height="32" x="8" y="12" patternUnits="userSpaceOnUse">
          <path d="M0 0H32M0 0V32" fill="none" stroke="currentColor" opacity=".24" />
          <circle r="1.4" fill="currentColor" opacity=".8" />
        </pattern>
        <pattern id="pixels" width="8" height="8" x="4" y="4" patternUnits="userSpaceOnUse">
          <circle r="2.6" fill="currentColor" />
        </pattern>
        <g id="wing">
          <path d="M544 268 420 645 316 520 460 357 283 482 148 432Z" />
          <path d="m297 544 57 69-84 29Z" />
        </g>
      </defs>
      <rect width="720" height="920" fill="url(#guides)" />
      <g stroke="currentColor" fill="none">
        <circle cx="360" cy="460" r="262" opacity=".4" />
        <circle cx="360" cy="460" r="291" strokeDasharray="2 9" opacity=".75" />
        <circle cx="360" cy="460" r="377" opacity=".18" />
        <path d="M-80 870 795 -5M-32 560 790 220M345 940 685 -80" opacity=".4" />
        <path d="M-50 927 251 630M-50 842 212 582" strokeWidth="2" opacity=".62" />
        <path className="flight-trace" d="M-50 895 254 592M580 230 765 45" strokeWidth="3" />
        <path
          d="M348 199h24M360 187v24M348 722h24M360 710v24M86 460h24M98 448v24M610 460h24M622 448v24"
          strokeWidth="2"
        />
        <use href="#wing" opacity=".3" transform="translate(-20 20)" />
        <use href="#wing" opacity=".6" transform="translate(-10 10)" />
      </g>
      <use href="#wing" className="flight-base" />
      <use href="#wing" fill="url(#pixels)" />
      <circle r="5" cx="544" cy="268" fill="currentColor" />
      <circle r="12" cx="544" cy="268" stroke="currentColor" fill="none" />
    </svg>
  )
}
