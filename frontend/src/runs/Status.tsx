import {
  Ban, Check, Circle, CircleAlert, CircleHelp, CircleStop, Clock, Flag, Pause,
  Play, SkipForward, TriangleAlert, X, type LucideIcon,
} from 'lucide-react'

const icons = new Map<string, LucideIcon>([
  ['passed', Check], ['failed', X], ['blocked', Ban], ['skipped', SkipForward],
  ['incomplete', CircleAlert], ['unverified', CircleHelp], ['completed', Flag],
  ['running', Play], ['paused', Pause], ['stopped', CircleStop],
  ['interrupted', TriangleAlert], ['queued', Clock],
])

export function Status({ value }: { value: string }) {
  const Icon = icons.get(value) ?? Circle
  return <span className="run-status" data-state={value}>
    <Icon aria-hidden="true" />
    {value.charAt(0).toUpperCase() + value.slice(1).replaceAll('_', ' ')}
  </span>
}
