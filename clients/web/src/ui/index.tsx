import { useId, useRef, type ComponentPropsWithRef, type ReactNode } from 'react'
import {
  CircleAlert,
  CircleCheck,
  Inbox,
  Info,
  LoaderCircle,
  Search as SearchIcon,
  TriangleAlert,
  X,
  type LucideIcon,
} from 'lucide-react'
import { humanize } from './format'
export * from './format'
export { Dialog, Drawer } from './overlay'

export function PageHeader({
  title,
  description,
  actions,
}: {
  title: string
  description?: ReactNode
  actions?: ReactNode
}) {
  return (
    <header className="page-header">
      <div>
        <h1>{title}</h1>
        {description && <div className="page-description">{description}</div>}
      </div>
      {actions && <div className="toolbar">{actions}</div>}
    </header>
  )
}

type ButtonProps = ComponentPropsWithRef<'button'> & {
  variant?: 'default' | 'primary' | 'quiet' | 'danger'
  small?: boolean
  busy?: boolean
  icon?: LucideIcon
}

export function Button({
  children,
  type = 'button',
  variant,
  className,
  small,
  busy,
  disabled,
  icon: Icon,
  ...props
}: ButtonProps) {
  const classes = ['btn', variant, small && 'small', className].filter(Boolean).join(' ')
  return (
    <button {...props} type={type} className={classes} aria-busy={busy} disabled={disabled || busy}>
      {busy ? (
        <LoaderCircle className="spin" size={16} aria-hidden />
      ) : (
        Icon && <Icon size={16} aria-hidden />
      )}
      {children}
    </button>
  )
}

export function IconButton({
  label,
  className,
  ...props
}: ButtonProps & { label: string; icon: LucideIcon }) {
  return (
    <Button
      variant="quiet"
      title={label}
      {...props}
      aria-label={label}
      className={`icon ${className ?? ''}`}
    />
  )
}

export function Field({
  label,
  hint,
  children,
  error,
}: {
  label: string
  hint?: ReactNode
  children: ReactNode
  error?: string
}) {
  return (
    <div className="field">
      <label>
        <span className="field-label">{label}</span>
        {children}
      </label>
      {hint && <div className="field-hint">{hint}</div>}
      {error && (
        <div role="alert" className="field-error">
          {error}
        </div>
      )}
    </div>
  )
}

export function Search({
  value,
  onChange,
  placeholder = 'Search…',
  label,
}: {
  value: string
  onChange: (value: string) => void
  placeholder?: string
  label?: string
}) {
  const ref = useRef<HTMLInputElement>(null)
  return (
    <div className="search-field">
      <SearchIcon size={16} aria-hidden />
      <input
        ref={ref}
        type="search"
        aria-label={label ?? placeholder}
        value={value}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
      />
      {value && (
        <IconButton
          small
          label="Clear search"
          icon={X}
          onClick={() => {
            onChange('')
            ref.current?.focus()
          }}
        />
      )}
    </div>
  )
}

export function JsonEditor({
  label,
  value,
  onChange,
  hint,
  rows = 12,
}: {
  label: string
  value: string
  onChange: (value: string) => void
  hint?: ReactNode
  rows?: number
}) {
  const id = useId()
  return (
    <Field label={label} hint={hint}>
      <textarea
        id={id}
        rows={rows}
        spellCheck={false}
        autoCapitalize="off"
        autoComplete="off"
        className="mono json-editor"
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
    </Field>
  )
}

export function Empty({
  title,
  description,
  icon: Icon = Inbox,
  action,
}: {
  title: string
  description?: ReactNode
  icon?: LucideIcon
  action?: ReactNode
}) {
  return (
    <div className="empty">
      <Icon size={28} strokeWidth={1.55} aria-hidden />
      <h2>{title}</h2>
      {description && <div className="muted">{description}</div>}
      {action && <div className="toolbar">{action}</div>}
    </div>
  )
}

const statusGroups = {
  pass: ['pass', 'available', 'healthy', 'approved', 'enabled', 'online', 'verified', 'resolved'],
  fail: ['fail', 'denied', 'rejected', 'quarantined'],
  attention: [
    'error',
    'blocked',
    'inconclusive',
    'partial',
    'unknown',
    'unavailable',
    'uncertain',
    'offline',
    'warning',
    'needs_attention',
  ],
  running: ['running', 'starting', 'stopping', 'aborting', 'in_progress', 'active'],
  waiting: ['not_run', 'queued', 'pending', 'waiting'],
} as const
const symbols = { pass: '✓', fail: '×', attention: '!', running: '▶', waiting: '○', neutral: '–' }

export function Status({
  status,
  label,
  compact,
}: {
  status: string
  label?: string
  compact?: boolean
}) {
  const group =
    (Object.keys(statusGroups) as Array<keyof typeof statusGroups>).find((key) =>
      statusGroups[key].some((value) => value === status.toLowerCase()),
    ) ?? 'neutral'
  const text = label ?? humanize(status)
  return (
    <span className={`status status-${group}`} title={text}>
      <span className="status-light" aria-hidden>
        {symbols[group]}
      </span>
      <span className={compact ? 'sr-only' : undefined}>{text}</span>
    </span>
  )
}

const notices = { info: Info, success: CircleCheck, danger: CircleAlert, warning: TriangleAlert }

export function Notice({
  tone = 'info',
  children,
}: {
  tone?: keyof typeof notices
  children: ReactNode
}) {
  const Icon = notices[tone]
  return (
    <div className={`notice notice-${tone}`} role={tone === 'danger' ? 'alert' : 'status'}>
      <Icon size={17} aria-hidden />
      <div>{children}</div>
    </div>
  )
}
