import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { ArrowRight, Eye, EyeOff, LoaderCircle, Server } from 'lucide-react'
import { Api } from '../api'
import { deployment, sessionToken } from '../connection'
import type { Catalog, Me } from '../generated'
import { Button, Empty, IconButton, Notice, errorMessage } from '../ui'
import { Brand, ThemeButton, darkMark } from './appearance'
import './session.css'

export type Session = {
  api: Api
  me: Me
  catalog: Catalog
  signOut?: () => void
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
  const [openAccess, setOpenAccess] = useState(false)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const connected = useRef<Api | null>(null)

  const connect = useCallback(async (server: string, token: string | null) => {
    setError('')
    setBusy(true)
    connected.current?.close()
    const disconnect = (message = '', clear = true) => {
      if (connected.current !== api) return
      connected.current = null
      api.close()
      if (clear) sessionToken(server, null)
      setSession(undefined)
      setBusy(false)
      setError(message)
      if (!message) location.hash = '#/targets'
    }
    const api = new Api(server, token, () =>
      disconnect(
        token === null
          ? 'Shared access has changed. Reconnect to load the current settings.'
          : 'The server rejected this token. Enter a valid access token.',
      ),
    )
    connected.current = api
    try {
      const [me, catalog] = await Promise.all([api.me(), api.catalog()])
      if (connected.current !== api) return
      if (token !== null) sessionToken(server, token)
      setSession({ api, me, catalog, signOut: token === null ? undefined : () => disconnect() })
      setBusy(false)
    } catch (reason) {
      disconnect(errorMessage(reason), false)
    }
  }, [])

  useEffect(() => {
    let active = true
    setError('')
    deployment()
      .then(({ origin: server, openAccess }) => {
        if (!active) return
        setOrigin(server)
        setOpenAccess(openAccess)
        const token = sessionToken(server)
        if (openAccess) {
          if (token !== null) sessionToken(server, null)
          void connect(server, null)
        } else if (token) void connect(server, token)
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
  if (!origin || openAccess) {
    return error ? (
      <Empty
        title={
          openAccess ? 'Could not connect to AirStrike' : 'Could not load the server configuration'
        }
        description={error}
        action={<Button onClick={() => setAttempt((value) => value + 1)}>Try again</Button>}
      />
    ) : (
      <Loading label={openAccess ? 'Connecting to AirStrike' : 'Loading server settings'} />
    )
  }
  const remembered = sessionToken(origin)
  if (remembered) {
    if (busy) return <Loading label="Connecting to AirStrike" />
    return (
      <Empty
        title="Could not reconnect"
        description={error}
        action={
          <>
            <Button
              onClick={() => {
                sessionToken(origin, null)
                setError('')
                location.hash = '#/targets'
              }}
            >
              Sign out
            </Button>
            <Button variant="primary" onClick={() => void connect(origin, remembered)}>
              Try again
            </Button>
          </>
        }
      />
    )
  }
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
          <path d="M0 0H32M0 0V32" fill="none" stroke="currentColor" opacity=".22" />
          <circle r="1.4" fill="currentColor" opacity=".7" />
        </pattern>
      </defs>
      <rect width="720" height="920" fill="url(#guides)" />
      <g stroke="currentColor" fill="none">
        <circle cx="360" cy="460" r="262" opacity=".44" />
        <circle cx="360" cy="460" r="291" strokeDasharray="2 9" />
        <circle cx="360" cy="460" r="377" opacity=".2" />
        <path
          d="M360 -40V960M-40 460H760M-124 816 360 267 844 816M130 956 360 267 590 956"
          opacity=".35"
        />
        <path d="M302 928V731M418 928V731M358 0V136" strokeWidth="1.5" opacity=".56" />
        <path className="flight-trace" d="M360 978V684M360 210V-32" strokeWidth="3" />
        <path
          d="M348 199h24M360 187v24M348 722h24M360 710v24M86 460h24M98 448v24M610 460h24M622 448v24"
          strokeWidth="2"
        />
      </g>
      <image href={darkMark} width="400" height="400" x="160" y="260" />
      <circle r="3.5" cx="360" cy="119" fill="currentColor" />
      <circle r="11" cx="360" cy="119" stroke="currentColor" fill="none" />
    </svg>
  )
}
