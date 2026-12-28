import { PageHeader, humanize } from '../../ui'
import { useWorkspace } from '../../workspace'
import { General } from './General'
import './settings.css'

export function SettingsPage() {
  const { target } = useWorkspace()
  return (
    <div className="settings-view">
      <PageHeader
        title="Target settings"
        description={`${target.name} · Revision ${target.revision} · ${humanize(target.access)}`}
      />
      <General />
    </div>
  )
}
