// Raw JSON keeps an integer's original digits through JSON.stringify. Browsers
// without this feature must reject it before showing a rounded value.
const native = JSON as JSON & {
  rawJSON?: (source: string) => unknown
  isRawJSON?: (value: unknown) => boolean
}

export function isRawNumber(value: unknown): boolean {
  return native.isRawJSON?.(value) ?? false
}

function unsafe(value: unknown): boolean {
  return typeof value === 'number' && (!Number.isFinite(value) ||
    (Number.isInteger(value) && !Number.isSafeInteger(value)))
}

const displayFields = new Set(['parameters', 'inputs', 'expected', 'actual', 'example', 'before', 'after'])
const invalidInput = 'Cannot save a JSON number outside the safe range of this editor.'

// Only opaque test values use JSON display. Metadata such as a timeout or
// revision must remain a normal number for comparison and arithmetic.
function validateMetadata(value: unknown): void {
  if (!value || typeof value !== 'object') return
  if (isRawNumber(value)) throw new RangeError('A number in the response is outside the safe range for this browser.')
  for (const [key, item] of Object.entries(value)) {
    if (!displayFields.has(key)) validateMetadata(item)
  }
}

export function parseJson(text: string, use: 'input' | 'response' | 'document' = 'input'): unknown {
  let wide = false
  const data = JSON.parse(text, (_key, value: unknown, context?: { source?: string }) => {
    if (!unsafe(value)) return value
    if (use === 'input') throw new RangeError(invalidInput)
    if (!native.rawJSON || !native.isRawJSON || !context?.source || !/^-?\d+$/.test(context.source)) {
      throw new RangeError('This browser cannot display a JSON number exactly. The value is outside its safe range.')
    }
    wide = true
    return native.rawJSON(context.source)
  })
  if (wide && use === 'response') validateMetadata(data)
  return data
}

export function jsonBody(body: unknown): string | undefined {
  return JSON.stringify(body, (_key, value) => {
    if (unsafe(value) || isRawNumber(value)) throw new RangeError(invalidInput)
    return value
  })
}
