import { useEffect, useRef, type ReactNode } from 'react'
import {
  Ban,
  BetweenHorizontalEnd,
  CheckCircle2,
  Circle,
  CircleDashed,
  CircleX,
  Clock3,
  Dices,
  FileCheck2,
  LoaderCircle,
  Repeat2,
  X,
} from 'lucide-react'
import { type Status, type Method, type Test } from './api'

const statuses = {
  passed: [CheckCircle2, 'Passed'],
  failed: [CircleX, 'Failed'],
  blocked: [Ban, 'Blocked'],
  running: [LoaderCircle, 'Running'],
  queued: [Clock3, 'Queued'],
  untested: [CircleDashed, 'Not run'],
  disabled: [Circle, 'Disabled'],
} as const
export function Badge({ status }: { status: Status | 'untested' | 'disabled' }) {
  const [Icon, label] = statuses[status]
  return (
    <span className={'badge ' + status}>
      <Icon size={15} />
      {label}
    </span>
  )
}
export function Technique({ method }: { method: Method }) {
  const Icon =
    { example: FileCheck2, boundary: BetweenHorizontalEnd, property: Dices, metamorphic: Repeat2 }[
      method.key
    ] ?? FileCheck2
  return (
    <span className={'tech ' + method.key}>
      <Icon size={16} />
      {method.name}
    </span>
  )
}
export function Spec({ test }: { test: Test }) {
  return (
    <div className="spec">
      <strong>Expected result</strong>
      <p>{test.expected}</p>
      <strong>Steps</strong>
      <ol>
        {test.steps.map((s, i) => (
          <li key={i}>{s}</li>
        ))}
      </ol>
      <details>
        <summary>Test source</summary>
        <code>{test.source}</code>
        <p>Time limit per host · {test.timeout}s</p>
      </details>
    </div>
  )
}
export function Modal({ title, close, children }: { title: string; close: () => void; children: ReactNode }) {
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const d = dialog.current!
    d.showModal()
    return () => d.close()
  }, [])
  return (
    <dialog
      ref={dialog}
      onCancel={close}
      aria-label={title}
      onClick={(e) => {
        if (e.target === dialog.current) close()
      }}
    >
      <div className="modal">
        <div className="line">
          <h2>{title}</h2>
          <button className="icon" onClick={close} aria-label="Close">
            <X />
          </button>
        </div>
        {children}
      </div>
    </dialog>
  )
}
