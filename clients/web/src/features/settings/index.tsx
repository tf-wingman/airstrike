import { pages, pathFor } from '../../routes'
import { PageHeader, humanize } from '../../ui'
import { useWorkspace } from '../../workspace'
import { AccessSection } from './Access'
import { General } from './General'
import { Revisions } from './Revisions'
import { DefinitionSection } from './DefinitionSection'
import './settings.css'

const tabs = {
  general: { label: 'General', render: General },
  access: { label: 'Access', render: AccessSection },
  revisions: { label: 'Revisions', render: Revisions },
  definition: { label: 'Definition', render: DefinitionSection },
}

export function SettingsPage() {
  const { target, route } = useWorkspace()
  const active =
    route.id && Object.hasOwn(tabs, route.id) ? (route.id as keyof typeof tabs) : 'general'
  const Content = tabs[active].render
  return (
    <div className="settings-view">
      <PageHeader
        title={pages.settings}
        description={`${target.name} · Revision ${target.revision} · ${humanize(target.access)}`}
      />
      <nav className="settings-links" aria-label={pages.settings}>
        {Object.entries(tabs).map(([id, tab]) => (
          <a
            key={id}
            href={pathFor(target.id, 'settings', id)}
            aria-current={active === id ? 'page' : undefined}
          >
            {tab.label}
          </a>
        ))}
      </nav>
      <Content key={target.id} />
    </div>
  )
}
