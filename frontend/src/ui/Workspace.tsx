import { Menu, PanelRightOpen } from 'lucide-react'
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import type { Theme } from '../theme'
import type { Navigate, Params, Product, ProfileProps, Section } from '../types'
import { Brand, Navigation, ProductPicker } from './WorkspaceMenu'
import './workspace.css'

interface WorkspaceProps {
  section: Section
  params: Params
  product?: Product
  products: Product[]
  navigate: Navigate
  selectProduct: (product: Product) => void
  theme: Theme
  setTheme: ProfileProps['setTheme']
  user?: string
  chat?: (open: boolean, close: () => void) => ReactNode
  children: ReactNode
}

function useMedia(query: string) {
  const [media] = useState(() => window.matchMedia(query))
  const [matches, setMatches] = useState(media.matches)
  useEffect(() => {
    const update = () => setMatches(media.matches)
    media.addEventListener('change', update)
    return () => media.removeEventListener('change', update)
  }, [media])
  return matches
}

export function Workspace(props: WorkspaceProps) {
  const { product, products, section, params, navigate, selectProduct, chat } = props
  const [showMenu, setShowMenu] = useState(false)
  const [showChat, setShowChat] = useState(false)
  const mobile = useMedia('(max-width: 759px)')
  const narrow = useMedia('(max-width: 959px)')
  const menu = useRef<HTMLDivElement>(null)
  const navigationTrigger = useRef<HTMLButtonElement>(null)
  const sidebar = useRef<HTMLElement>(null)
  const chatTrigger = useRef<HTMLButtonElement>(null)
  const main = useRef<HTMLElement>(null)

  const drawer = mobile && showMenu
  const canChat = chat && section !== 'projects' && section !== 'profile'
  const expanded = Boolean(canChat && showChat)
  const overlay = narrow && expanded

  useLayoutEffect(() => {
    const area = main.current!
    area.scrollTop = 0
    if (document.activeElement !== document.body && !area.contains(document.activeElement)) {
      area.focus({ preventScroll: true })
    }
  }, [product?.id, section, params.action])

  useLayoutEffect(() => {
    if (!drawer) return
    menu.current?.querySelector('button')?.focus()
    return () => { requestAnimationFrame(() => navigationTrigger.current?.focus()) }
  }, [drawer])

  useLayoutEffect(() => {
    if (!expanded) return
    const target = sidebar.current?.querySelector('textarea') ?? sidebar.current?.querySelector('button')
    target?.focus()
    return () => { requestAnimationFrame(() => chatTrigger.current?.focus()) }
  }, [expanded])

  useEffect(() => {
    if (narrow) setShowChat(false)
    setShowMenu(false)
  }, [mobile, narrow, product?.id, section, params])

  const close = () => setShowMenu(false)
  const closeChat = () => setShowChat(false)

  return <div className="as-workspace" data-expanded={expanded}
    onKeyDown={event => {
      if (event.defaultPrevented || event.key !== 'Escape') return
      if (drawer) close()
      else if (overlay || sidebar.current?.contains(event.target as Node)) closeChat()
    }}
  >
    {(drawer || overlay) && <div aria-hidden="true" className="as-scrim" onClick={drawer ? close : closeChat} />}
    <div className="as-sidebar panel" id="navigation" ref={menu} hidden={mobile && !drawer}
      inert={overlay} role={drawer ? 'dialog' : undefined} aria-modal={drawer || undefined}
      aria-label={drawer ? 'Navigation' : undefined}>
      <a href="#workspace" className="as-skip" onClick={event => {
        event.preventDefault()
        main.current?.focus()
      }} hidden={mobile}>Skip to work area</a>
      <Navigation {...props} close={close} />
    </div>
    <div className="as-area" inert={drawer || overlay}>
      {(product || mobile) && <header className="as-toolbar">
        <button className="icon-button as-mobile" ref={navigationTrigger} aria-label="Open navigation"
          aria-expanded={drawer} aria-controls="navigation" onClick={() => setShowMenu(true)}>
          <Menu size={20} />
        </button>
        {product ? <ProductPicker {...{ product, products, navigate, selectProduct }} /> : <Brand />}
        {canChat && <button className="ghost as-chat-trigger" ref={chatTrigger}
          aria-controls="coordinator" aria-expanded={expanded} aria-label="Coordinator"
          title="Coordinator" onClick={() => setShowChat(!expanded)}>
          <PanelRightOpen size={17} /><span>Coordinator</span>
        </button>}
      </header>}
      <main id="workspace" ref={main} tabIndex={-1}>{props.children}</main>
    </div>
    <aside className="as-coordinator panel" id="coordinator" ref={sidebar}
      hidden={!expanded} aria-label="Coordinator" role={overlay ? 'dialog' : undefined}
      aria-modal={overlay || undefined}>{chat?.(expanded, closeChat)}</aside>
  </div>
}
