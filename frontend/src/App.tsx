import { useCallback, useEffect, useState } from 'react'
import { useResource } from './api'
import { Coordinator } from './chat'
import { Plan } from './plan'
import { Profile, Projects } from './projects'
import { Runs } from './runs'
import { Suites } from './suites'
import { useAppearance } from './theme/useAppearance'
import type { Navigate, Product, Section } from './types'
import { useNavigation } from './ui/navigation'
import { Workspace } from './ui/Workspace'

const titles: Record<Section, string> = {
  projects: 'Products', profile: 'My Profile', plan: 'Plan', suites: 'Suites', runs: 'Runs',
}

const views = { plan: Plan, suites: Suites, runs: Runs }

function Warning({ text, retry }: { text: string; retry: () => void }) {
  return <div className="as-warning error row" role="alert">
    <span>{text}</span><button className="small" onClick={retry}>Retry</button>
  </div>
}

export function App() {
  const { route, navigate: go, setContext, context } = useNavigation()
  const { section, params } = route
  const { theme, setTheme, error, profile } = useAppearance()
  const [refreshKey, setRefreshKey] = useState(0)
  const refresh = useCallback(() => setRefreshKey(value => value + 1), [])
  const directory = useResource<Product[]>('/api/projects', refreshKey)

  // A saved product is available immediately, even while the directory refreshes.
  const [saved, setSaved] = useState<{ product: Product; previous?: Product[] }>()
  const products = directory.data ?? []
  const editing = section === 'projects' && (params.id || params.action === 'new')
  const id = editing ? params.id ?? '' : route.product
  const product = saved && saved.product.id === id && saved.previous === directory.data
    ? saved.product
    : products.find(entry => entry.id === id)

  const navigate = useCallback<Navigate>((page, fields) => {
    go(page, fields, id || route.product)
  }, [go, id, route.product])

  function selectProduct(item: Product) {
    if (go('plan', {}, item.id) && !products.includes(item)) setSaved({ product: item, previous: directory.data })
  }

  useEffect(() => {
    document.title = [titles[section], product?.name, 'AirStrike'].filter(Boolean).join(' · ')
  }, [section, product?.name])

  const shared = { navigate, setContext, params, refresh }
  const View = section === 'projects' || section === 'profile' ? null : views[section]
  const page = product ? { ...shared, refreshKey, product } : null

  function content() {
    if (section === 'profile') {
      return <Profile navigate={navigate} setContext={setContext} theme={theme.id} setTheme={setTheme} />
    }
    if (!directory.data) {
      return directory.loading ? <p className="page muted" role="status">Loading products…</p> : null
    }
    if (section === 'projects') {
      return <Projects {...shared} products={products} selectProduct={selectProduct} />
    }
    if (View && page) return <View key={page.product.id} {...page} />
    return <div className="page empty">
      <h1>Product unavailable</h1>
      <p role="alert">Select a product to open this workspace.</p>
      <button onClick={() => go('projects', {}, '')}>View products</button>
    </div>
  }

  return <Workspace {...{ section, params, product, products, selectProduct, navigate, theme, setTheme }}
    user={profile.data?.user}
    chat={page ? (open, onClose) => (
      <Coordinator key={page.product.id} {...page} {...{ open, onClose, context }} page={section} />
    ) : undefined}
  >
    {error && <Warning text={error} retry={() => setTheme(theme.id)} />}
    {profile.error && section !== 'profile' && !directory.error &&
      <Warning text={'Profile unavailable. ' + profile.error} retry={profile.reload} />}
    {directory.error && <Warning text={'Products unavailable. ' + directory.error} retry={directory.reload} />}
    {content()}
  </Workspace>
}
