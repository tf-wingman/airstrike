import { useCallback, useEffect, useRef, useState } from 'react'
import type { Context, Params, Section } from '../types'

interface Route {
  section: Section
  product: string
  params: Params
}

const sections: Section[] = ['projects', 'plan', 'suites', 'runs', 'profile']

function readRoute(): Route {
  const { section, product = '', ...params } = Object.fromEntries(new URLSearchParams(location.search))
  return { section: sections.find(name => name === section) ?? 'projects', product, params }
}

function link({ section, product, params }: Route) {
  const query = new URLSearchParams(params)
  query.set('section', section)
  if (product) query.set('product', product)
  else query.delete('product')
  return '?' + query
}

export function useNavigation() {
  const [route, setRoute] = useState(readRoute)
  const [context, updateContext] = useState<Context>({})
  const dirty = useRef(false)
  const position = useRef<number>(history.state?.airstrike ?? 0)

  const setContext = useCallback((value: Context) => {
    // A successful save can clear this guard and navigate in the same event.
    dirty.current = Boolean(value.dirty)
    updateContext(value)
  }, [])

  const enter = useCallback((next: Route) => {
    if (dirty.current && !window.confirm('Discard unsaved changes and leave this view?')) return false
    setContext({})
    setRoute(next)
    return true
  }, [setContext])

  const navigate = useCallback((section: Section, params: Params = {}, product = route.product) => {
    const next = { section, product, params }
    if (link(next) === link(route)) return true
    if (!enter(next)) return false
    history.pushState({ airstrike: ++position.current }, '', link(next))
    return true
  }, [route, enter])

  useEffect(() => {
    history.replaceState({ airstrike: position.current }, '')
    function backOrForward(event: PopStateEvent) {
      const nextPosition = event.state?.airstrike
      if (nextPosition === position.current) return
      if (enter(readRoute())) {
        position.current = nextPosition ?? 0
      } else if (typeof nextPosition === 'number') {
        // Return to the guarded entry without overwriting the browser's history.
        history.go(position.current - nextPosition)
      } else {
        history.pushState({ airstrike: position.current }, '', link(route))
      }
    }
    window.addEventListener('popstate', backOrForward)
    return () => window.removeEventListener('popstate', backOrForward)
  }, [route, enter])

  useEffect(() => {
    if (!context.dirty) return
    const preventLoss = (event: BeforeUnloadEvent) => {
      if (dirty.current) event.preventDefault()
    }
    window.addEventListener('beforeunload', preventLoss)
    return () => window.removeEventListener('beforeunload', preventLoss)
  }, [context.dirty])

  return { route, navigate, context, setContext }
}
