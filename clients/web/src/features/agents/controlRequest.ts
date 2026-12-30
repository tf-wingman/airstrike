import type { ChatAction } from '../../generated'

const controls = ['cell', 'row', 'host', 'resource', 'case', 'agent', 'campaign', 'program']

// Match the complete user input, including the optional mode. The backend
// repeats this check with the selected control and validates its saved state.
// Keep in sync with contracts/src/agent/controls.rs via the shared examples.
export function controlRequest(content: string, kind?: string): ChatAction | undefined {
  if (kind !== undefined && !controls.includes(kind)) return
  const normalized = content
    .split(/\p{White_Space}+/u)
    .filter(Boolean)
    .join(' ')
  if (/[^\p{ASCII}]/u.test(normalized)) return
  const text = normalized
    .replace(/^\/edit /, '')
    .toLowerCase()
    .replace(/ ?[.!]$/, '')
    .replace(/^(?:please,?|kindly) /, '')
    .replace(/,? please$/, '')
  const separator = text.indexOf(' ')
  if (separator === -1) return
  const verb = text.slice(0, separator)
  const rest = text.slice(separator + 1)
  const matrix = / in (?:this|the|this spec) matrix$/
  let object = rest.replace(matrix, '')
  const inMatrix = object !== rest
  let action: ChatAction
  if (['enable', 'tick', 'check'].includes(verb)) action = 'enable'
  else if (['disable', 'untick', 'uncheck'].includes(verb)) action = 'disable'
  else if (['turn', 'switch', 'toggle', 'set'].includes(verb)) {
    const on = /^on | on$/
    const off = /^off | off$/
    if (on.test(object)) {
      object = object.replace(on, '')
      action = 'enable'
    } else if (off.test(object)) {
      object = object.replace(off, '')
      action = 'disable'
    } else if (verb === 'toggle') action = 'toggle'
    else return
  } else return

  const noun = /^(it|this|that)$/.test(object)
    ? ''
    : /^(?:this|that|the selected|the highlighted) (.+)$/.exec(object)?.[1]
  if (noun === undefined) return
  let required: string | undefined
  if (noun === 'matrix cell') required = 'cell'
  else if (noun === 'configuration' || noun === 'variant') required = 'row'
  else if (noun === 'test case') required = 'case'
  else if (controls.includes(noun)) required = noun
  else if (
    ![
      '',
      'one',
      'button',
      'control',
      'setting',
      'option',
      'toggle',
      'switch',
      'box',
      'checkbox',
      'check box',
      'tick box',
    ].includes(noun)
  )
    return
  if (required && kind && required !== kind) return
  const selected = required ?? kind
  if ((inMatrix || verb === 'check') && selected && selected !== 'cell' && selected !== 'row')
    return
  return action
}
