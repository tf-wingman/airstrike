function role(token: string) {
  if (token.startsWith('"')) return 'syntax-string'
  if (token === 'null' || token === 'true' || token === 'false') return 'syntax-constant'
  if (/^[-0-9]/.test(token)) return 'syntax-number'
  return 'syntax-neutral'
}

// Accept the existing serialized display value. Keep quotes, whitespace and
// integer digits exactly as supplied, including the unquoted Missing marker.
export function JsonLiteral({ children: text = '', block }: { children: string, block?: boolean }) {
  const Tag = block ? 'pre' : 'code'
  if (!text.startsWith('{') && !text.startsWith('[')) return <Tag className={role(text)}>{text}</Tag>

  // Only formatted JSON reaches this path. Odd parts are complete tokens.
  const parts = text.split(/("(?:\\.|[^"\\])*"|true|false|null|-?\d+(?:\.\d+)?(?:e[+-]?\d+)?)/i)
  return <Tag className="syntax-neutral">{parts.map((part, i) => {
    if (i % 2 === 0) return part
    const name = parts[i + 1].startsWith(':') ? 'syntax-keyword' : role(part)
    return <span key={i} className={name}>{part}</span>
  })}</Tag>
}
