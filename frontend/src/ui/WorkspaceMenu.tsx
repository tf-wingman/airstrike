import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import {
  Blocks, Box, Check, ChevronDown, ChevronsUpDown, CircleUserRound, GitCommitHorizontal,
  Layers, ListChecks, LockKeyhole, Palette, Play, Plus, X,
} from 'lucide-react'
import { themes, type Theme } from '../theme'
import './menu.css'
import type { Navigate, Product, ProfileProps, Section } from '../types'

interface MenuProps {
  name: string
  trigger: ReactNode
  children: ReactNode
}

function Menu({ name, trigger, children }: MenuProps) {
  const id = useId()
  const [open, setOpen] = useState(false)
  const container = useRef<HTMLDivElement>(null)
  const toggle = useRef<HTMLButtonElement>(null)

  useEffect(() => {
    if (!open) return
    function outside(event: PointerEvent) {
      if (!container.current?.contains(event.target as Node)) setOpen(false)
    }
    document.addEventListener('pointerdown', outside)
    return () => document.removeEventListener('pointerdown', outside)
  }, [open])

  function returnFocus() {
    setOpen(false)
    toggle.current?.focus()
  }

  return <div className="as-menu" ref={container}
    onBlur={event => {
      if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false)
    }}
    onKeyDown={event => {
      if (open && event.key === 'Escape') {
        event.stopPropagation()
        returnFocus()
      }
    }}
  >
    <button className="ghost" ref={toggle} aria-label={name} aria-expanded={open} aria-controls={open ? id : undefined}
      title={name} onClick={() => setOpen(value => !value)}>{trigger}</button>
    {open && <div id={id} role="group" aria-label={name} className="as-options panel"
      onClick={event => {
        if ((event.target as HTMLElement).closest('button')) returnFocus()
      }}>{children}</div>}
  </div>
}

export function Brand() {
  return <span className="as-brand">
    <svg aria-hidden="true" width="32" height="28" viewBox="0 0 36 32" fill="currentColor">
      <path d="M0 29 16 3h7L12 22h9l4 7H0Zm24-22 12 22h-7l-9-15 4-7Z" />
    </svg>
    <span>AirStrike</span>
  </span>
}

const workspace = [
  { section: 'plan', name: 'Plan', Icon: ListChecks },
  { section: 'suites', name: 'Suites', Icon: Layers },
  { section: 'runs', name: 'Runs', Icon: Play },
] as const

interface NavProps {
  section: Section
  product?: Product
  navigate: Navigate
  close: () => void
  theme: Theme
  setTheme: ProfileProps['setTheme']
  user?: string
}

export function Navigation({ section, product, navigate, close, theme, setTheme, user }: NavProps) {
  const item = (name: Section) => ({
    'aria-current': section === name ? 'page' as const : undefined,
    className: section === name ? 'ghost selected' : 'ghost',
    onClick: () => { close(); navigate(name) },
  })
  return <>
    <div className="as-identity">
      <Brand />
      <button className="icon-button as-mobile" aria-label="Close navigation" onClick={close}>
        <X size={19} />
      </button>
    </div>
    <nav aria-label="Products and testing" className="as-nav">
      <button {...item('projects')} aria-label="Products" title="Products"><Blocks size={18} /><span>Products</span></button>
      <div className="as-group">Workspace{!product && <LockKeyhole size={13} />}</div>
      {workspace.map(({ section: name, name: label, Icon }) =>
        <button key={name} {...item(name)} aria-label={label}
          title={product ? label : 'Select a product first'} disabled={!product}>
          <Icon size={18} /><span>{label}</span>
        </button>)}
    </nav>
    <div className="as-personal">
      <Menu name="Theme" trigger={<>
        <Palette size={18} /><span>Theme</span><ChevronsUpDown size={15} />
      </>}>
        {themes.map(option => <button key={option.id} className="ghost"
          aria-pressed={theme.id === option.id} onClick={() => setTheme(option.id)}>
          <svg aria-hidden="true" width="27" height="18" viewBox="0 0 27 18">
            <rect width="27" height="18" rx="3" fill={option.panel} />
            <path d="M10 2H25V16H10Z" fill={option.canvas} />
            <path d="M3 5H7M3 9H7M3 13H7" stroke={option.panelText} strokeWidth="1.5" />
            <path d="M13 6H21" stroke={option.syntax?.heading ?? option.text} strokeWidth="2" />
            <path d="M13 11H22" stroke={option.primary} strokeWidth="4" />
          </svg>
          {option.name}{theme.id === option.id && <Check size={16} />}
        </button>)}
      </Menu>
      <button {...item('profile')} aria-label="My Profile" title="My Profile">
        {user ? <span className="as-avatar" aria-hidden="true">{user[0].toUpperCase()}</span>
          : <CircleUserRound size={20} />}
        <span className="as-account">My Profile{user && <small className="muted">{user}</small>}</span>
      </button>
    </div>
  </>
}

interface PickerProps {
  product: Product
  products: Product[]
  selectProduct: (product: Product) => void
  navigate: Navigate
}

export function ProductPicker({ product, products, selectProduct, navigate }: PickerProps) {
  const source = product.source_revision
  return <div className="as-target">
    <Menu name={`Switch product from ${product.name}`} trigger={<>
      <Box size={18} /><span className="syntax-string" title={product.name}>{product.name}</span><ChevronDown size={15} />
    </>}>
      {products.map(item => (
        <button className="ghost" key={item.id} title={item.tests} aria-pressed={item.id === product.id}
          onClick={() => selectProduct(item)}>
          <Box size={16} />
          <span className="syntax-string">{item.name}<small>{item.tests}</small></span>
          {item.id === product.id && <Check size={16} />}
        </button>
      ))}
      <hr />
      <button className="ghost" onClick={() => navigate('projects', { action: 'new' })}>
        <Plus />Add product
      </button>
      <button className="ghost" onClick={() => navigate('projects')}>
        <Blocks />Manage products
      </button>
    </Menu>
    <span className="as-revision muted" title={source || undefined}>
      {source ? <>
        <GitCommitHorizontal size={17} />Current source
        <code>{source.slice(0, 12)}</code>
      </> : product.source ? 'Revision unavailable' : 'External target'}
    </span>
  </div>
}
