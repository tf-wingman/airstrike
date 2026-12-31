import { useState } from 'react'
import { Check, CircleUserRound, Copy, LogOut } from 'lucide-react'
import { Button, Dialog, IconButton, Notice } from '../ui'
import type { Session } from './session'

export function AccountButton({ session }: { session: Session }) {
  const [open, setOpen] = useState(false)
  const [copied, setCopied] = useState<'success' | 'failed'>()
  const { api, me, signOut } = session
  async function copy() {
    try {
      await navigator.clipboard.writeText(me.id)
      setCopied('success')
    } catch {
      setCopied('failed')
    }
  }
  return (
    <>
      <Button
        variant="quiet"
        icon={CircleUserRound}
        aria-label="Account"
        title={me.name}
        onClick={() => {
          setCopied(undefined)
          setOpen(true)
        }}
      >
        <span className="truncate">{me.name}</span>
      </Button>
      {open && (
        <Dialog
          title="Account"
          onClose={() => setOpen(false)}
          footer={
            signOut && (
              <Button icon={LogOut} onClick={signOut}>
                Sign out
              </Button>
            )
          }
        >
          <div className="stack">
            <div>
              <h3>{me.name}</h3>
              <p className="muted small-text">
                {!signOut && 'Shared access · '}
                {me.admin && 'Administrator · '}
                {api.origin}
              </p>
            </div>
            <div>
              <label className="field-label" htmlFor="principal-id">
                Principal ID
              </label>
              <span className="row">
                <input
                  id="principal-id"
                  readOnly
                  value={me.id}
                  className="mono"
                  onFocus={(event) => event.target.select()}
                />
                <IconButton
                  label={copied === 'success' ? 'Copied' : 'Copy principal ID'}
                  icon={copied === 'success' ? Check : Copy}
                  onClick={() => void copy()}
                />
              </span>
              <span className="small-text muted">
                Share this ID with a Target owner to request access.
              </span>
            </div>
            {copied === 'failed' && (
              <Notice tone="warning">Select the principal ID and copy it manually.</Notice>
            )}
          </div>
        </Dialog>
      )}
    </>
  )
}
