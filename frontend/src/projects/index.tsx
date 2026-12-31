import { CircleAlert, Plus, Settings2 } from 'lucide-react'
import type { ProjectsProps } from '../types'
import { ProductForm } from './ProductForm'
import './directory.css'

export { Profile } from './Profile'

function Revision({ value, missing }: { value: string, missing: string }) {
  if (value) return <code title={value}>{value.slice(0, 10)}</code>
  return <strong className="product-missing"><CircleAlert aria-hidden="true" /> {missing}</strong>
}

export function Projects(props: ProjectsProps) {
  const { products, params, navigate, selectProduct } = props
  if (params.action === 'edit' || params.id) {
    const product = products.find(item => item.id === params.id)
    if (product) return <ProductForm key={product.id} {...props} product={product} />
    return (
      <div className="page stack">
        <h1>Product settings</h1>
        <p role="alert" className="error">This product is unavailable.</p>
        <div className="actions"><button onClick={() => navigate('projects')}>All products</button></div>
      </div>
    )
  }
  if (params.action === 'new' || !products.length) return <ProductForm key="new" {...props} />

  return (
    <div className="page">
      <header className="page-header">
        <div>
          <h1>Products</h1>
          <p className="muted">Select a product to open its plan.</p>
        </div>
        <button className="primary" onClick={() => navigate('projects', { action: 'new' })}>
          <Plus aria-hidden="true" /> Add product
        </button>
      </header>
      <ul className="product-list">
        {products.map(product => (
          <li key={product.id}>
            <div>
              <h2><button className="link" onClick={() => selectProduct(product)}>{product.name}</button></h2>
              <p className="muted">{product.targets.length === 0
                ? 'Planning only'
                : product.targets.length + (product.targets.length === 1 ? ' authorized target' : ' authorized targets')}</p>
            </div>
            <dl>
              {product.source ? (
                <>
                  <dt>Source</dt>
                  <dd><Revision value={product.source_revision} missing="Source revision unavailable" /> <code>{product.source}</code></dd>
                </>
              ) : (
                <>
                  <dt>Inputs</dt>
                  <dd>{product.inputs.map(item => item.kind).join(', ')}</dd>
                </>
              )}
              <dt>Tests</dt>
              <dd><Revision value={product.head} missing="Test repository unavailable" /> <code>{product.tests}</code></dd>
            </dl>
            <button aria-label={'Settings for ' + product.name}
              onClick={() => navigate('projects', { action: 'edit', id: product.id })}>
              <Settings2 aria-hidden="true" /> Settings
            </button>
          </li>
        ))}
      </ul>
    </div>
  )
}
