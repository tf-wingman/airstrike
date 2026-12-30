import { Bot, ShieldCheck, UserRound } from 'lucide-react'
import type { Message } from '../../generated'
import { Notice, Status, shortId, timestamp } from '../../ui'
import { useWorkspace } from '../../workspace'
import { Output } from '../execution/output'
import { modeFor, referenceMarker } from './chatModes'
import { controlRequest } from './controlRequest'
import './chat.css'

export function Transcript({ messages, name }: { messages: Message[]; name: string }) {
  const direct = new Map<string, string>()
  for (const m of messages) {
    if (m.role !== 'user' || m.model) continue
    if (modeFor(m.content).command === '/approve') direct.set(m.id, 'Deterministic approval')
    else if (controlRequest(m.content.split(referenceMarker, 1)[0]))
      direct.set(m.id, 'Direct control')
  }
  return messages.map((message) => (
    <Entry
      key={message.id}
      message={message}
      name={name}
      deterministic={
        message.role === 'assistant' && !message.model && message.reply_to
          ? direct.get(message.reply_to)
          : undefined
      }
    />
  ))
}

function Entry({
  message,
  name: agent,
  deterministic,
}: {
  message: Message
  name: string
  deterministic?: string
}) {
  const { me } = useWorkspace()
  const user = message.role === 'user'
  const Icon = user ? UserRound : deterministic ? ShieldCheck : Bot
  const name = user
    ? message.actor === me.id
      ? 'You'
      : 'Member ' + shortId(message.actor)
    : message.role === 'system' || deterministic
      ? 'AirStrike'
      : agent
  const split = user ? message.content.indexOf(referenceMarker) : -1
  const body = split < 0 ? message.content : message.content.slice(0, split)
  return (
    <article className="agents-entry">
      <span className={'agents-author' + (user ? '' : ' agents-author-agent')}>
        <Icon size={16} aria-hidden />
      </span>
      <div className="agents-compact">
        <div className="toolbar small-text muted">
          <strong title={user ? message.actor : undefined}>{name}</strong>
          {deterministic && <span>{deterministic}</span>}
          <time dateTime={message.created_at}>{timestamp(message.created_at)}</time>
          {message.status !== 'completed' && <Status status={message.status} />}
        </div>
        {body && (
          <div className="agents-message">
            <Output text={body} />
          </div>
        )}
        {split >= 0 && (
          <details className="small-text muted">
            <summary>Attached context</summary>
            <pre className="agents-code">
              <Output text={message.content.slice(split + referenceMarker.length)} />
            </pre>
          </details>
        )}
        {message.error && (
          <Notice tone="danger">
            <Output text={message.error} />
          </Notice>
        )}
        {!user && message.model && (
          <div className="small-text muted">
            {message.model} · {message.effort || 'Effort unreported'}
          </div>
        )}
        {message.status === 'uncertain' && (
          <Notice tone="warning">
            Check for effects in Target history before sending another request.
          </Notice>
        )}
      </div>
    </article>
  )
}
