// Escape terminal and bidi control characters before filtering, displaying or
// copying worker output. Leave tabs and line feeds intact for diagnostics.
export function displayOutput(text: string) {
  return text.replace(
    /[\x00-\x08\x0b-\x1f\x7f-\x9f\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/g,
    (char) => {
      const code = char.charCodeAt(0)
      return code < 256
        ? '\\x' + code.toString(16).padStart(2, '0')
        : '\\u' + code.toString(16).padStart(4, '0')
    },
  )
}

export function searchPattern(query: string) {
  return query ? new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'iu') : null
}

// One mark per log entry bounds DOM growth on repetitive worker output.
export function Output({ text, pattern }: { text: string; pattern?: RegExp | null }) {
  const safe = displayOutput(text)
  const match = pattern?.exec(safe)
  if (!match) return safe
  return (
    <>
      {safe.slice(0, match.index)}
      <mark>{match[0]}</mark>
      {safe.slice(match.index + match[0].length)}
    </>
  )
}
