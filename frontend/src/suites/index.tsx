import { useEffect, useLayoutEffect, useRef } from 'react'
import { useResource } from '../api'
import type { PageProps } from '../types'
import { Directory } from './Directory'
import { create } from './draft'
import { Editor, locationOf } from './Editor'
import { ObligationLinks } from './ObligationLinks'
import { Review } from './Review'
import type { Tree } from './records'
import type { AssetFile } from './Sheet'
import './suites.css'

function Workspace({ tree, endpoint, ...props }: PageProps & { tree: Tree, endpoint: string }) {
  const { navigate, params } = props
  const { suite, case_id, procedure, action, view } = params
  const source = case_id && Object.hasOwn(tree.journey_sources ?? {}, case_id)
    ? tree.journey_sources?.[case_id] : procedure
  const found = source ? tree.procedures.find(p => p.id === source)
    : case_id ? tree.cases.find(c => c.id === case_id)
      : tree.suites.find(s => s.id === suite)
  const kind = view === 'cases' || view === 'procedures' ? view : 'suites'
  const record = action === 'new' ? create(kind, suite) : found
  const editing = action === 'new' || action === 'edit'
  const selected = suite || case_id || procedure

  return <>
    {!!tree.issues?.length && <details className="notice suite-review-panel">
      <summary>Repository issues · {tree.issues.length}</summary>
      <ul>{tree.issues.map((issue, index) => <li key={index}>{issue}</li>)}</ul>
    </details>}
    {tree.head !== tree.revision && !editing && <p className="notice suite-review-panel">
      Earlier test snapshot <code title={tree.revision}>{tree.revision.slice(0, 10)}</code>.{' '}
      <button className="link" onClick={() => navigate('suites', record ? locationOf(record) : { view: kind })}>Open latest</button>
    </p>}
    {record ? editing
      ? <Editor {...props} {...{ endpoint, tree, record }}/>
      : action === 'links' && 'suite_id' in record
        ? <ObligationLinks {...props} {...{ endpoint, tree, record }}/>
        : <Review key={tree.revision} {...props} {...{ endpoint, tree, record }}/>
      : selected || editing ? <div className="empty">
        <h1>Record unavailable</h1>
        <p>This snapshot does not include the requested design. Check the repository issues or open the latest suites.</p>
        <button onClick={() => navigate('suites')}>Open suites</button>
      </div> : <Directory {...props} tree={tree}/>}
  </>
}

export function Suites(props: PageProps) {
  const { product, params, refreshKey, setContext } = props
  const endpoint = '/api/projects/' + encodeURIComponent(product.id)
  const path = JSON.stringify([product.id, params])
  const root = useRef<HTMLDivElement>(null)
  const pin = params.case_id && params.case_revision
  const query = new URLSearchParams({
    path: 'cases/' + params.case_id + '.json', case_revision: params.case_revision, revision: params.revision ?? ''
  })
  const pinned = useResource<AssetFile>(pin ? endpoint + '/assets?' + query : null, refreshKey)
  const revision = pin ? pinned.data?.revision : params.revision
  const resource = useResource<Tree>(pin && !revision ? null : endpoint + '/tree' +
    (revision ? '?' + new URLSearchParams({ revision }) : ''), refreshKey)
  const tree = resource.data
  const error = pinned.error || resource.error

  useLayoutEffect(() => {
    const main = root.current?.closest('main')
    if (main) main.scrollTop = 0
  }, [path])
  useEffect(() => {
    if (!tree) setContext({})
  }, [tree, setContext])

  return <div className="page suite-workspace" ref={root}>
    {error && <p role="alert" className="error">
      {error} <button className="link" onClick={pinned.error ? pinned.reload : resource.reload}>Retry</button>
    </p>}
    {!tree && !error && <p role="status">Loading suites…</p>}
    {tree && <Workspace key={path} {...props} tree={tree} endpoint={endpoint}/>}
  </div>
}
