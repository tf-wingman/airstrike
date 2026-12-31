import { CalendarPlus, Play } from 'lucide-react'
import type { PageProps } from '../types'
import { Detail } from './Detail'
import { History } from './History'
import { Schedules } from './Schedules'
import { Setup } from './Setup'

export function Runs(props: PageProps) {
  const { params, navigate, product } = props
  if (params.run) return <Detail key={params.run} {...props} />
  if (params.action === 'new' || params.action === 'schedule') {
    return <Setup key={params.schedule || params.action} {...props} />
  }
  const schedules = params.view === 'schedules'
  return <div className="page">
    <header className="page-header">
      <div>
        <h1>Runs</h1>
        <p className="muted">{product.name} · {schedules ? 'Recurring runs' : 'Execution history and reports'}</p>
      </div>
      <div className="actions">
        {schedules
          ? <button className="primary" onClick={() => navigate('runs', { action: 'schedule' })}><CalendarPlus aria-hidden="true" />New schedule</button>
          : <button className="primary" onClick={() => navigate('runs', { action: 'new' })}><Play aria-hidden="true" />New run</button>}
      </div>
    </header>
    <nav className="tabs" aria-label="Runs">
      <button aria-current={!schedules ? 'page' : undefined} onClick={() => navigate('runs')}>History</button>
      <button aria-current={schedules ? 'page' : undefined} onClick={() => navigate('runs', { view: 'schedules' })}>Schedules</button>
    </nav>
    {schedules ? <Schedules {...props} /> : <History {...props} />}
  </div>
}
