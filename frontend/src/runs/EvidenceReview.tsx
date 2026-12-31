import { useState } from 'react'
import { useResource } from '../api'
import { Issues } from './Overview'
import { count } from './campaign'
import { requiredGaps, type Run, type Counts } from './run'

interface Review {
  generation: number
  source_revision: string
  test_revision: string
  counts: Counts
  obligations: Record<string, string[]>
  unavailable_count: number
}

/** An on-demand comparison. Always leave the original report visible. */
export function EvidenceReview({ path, run }: { path: string; run: Run }) {
  const [request, setRequest] = useState(0)
  const { data, error, loading } = useResource<Review>(
    request ? path + '/review?generation=' + run.generation : null, request)
  const mismatch = data && (data.generation !== run.generation ||
    data.source_revision !== run.source_revision || data.test_revision !== run.test_revision)
  const gaps = data && !mismatch && !error && !loading && Object.entries(data.obligations)
    .filter(([, reasons]) => reasons.length)
    .map(([id, reasons]) => id + ' · ' + reasons.join(' · '))

  return <section className="stack" aria-label="Release evidence">
    <div className="row">
      <button onClick={() => setRequest(n => n + 1)} disabled={loading}>
        {loading ? 'Checking evidence…' : 'Review release evidence'}
      </button>
      <small>Compare the saved run with current acceptances and the target build.</small>
    </div>
    {error && <p className="error" role="alert">{error}</p>}
    {!loading && !error && mismatch && <p role="alert" className="error">The review refers to another run revision.</p>}
    {data && gaps && <div className="notice">
      <p role="status"><strong>At review · {requiredGaps(data.counts)}</strong></p>
      <p>The saved report stays unchanged. This review does not approve a release.</p>
      {data.unavailable_count > 0 && <p>{count(data.unavailable_count, 'unavailable evidence file')}</p>}
      {gaps.length > 0 && <Issues title="Missing evidence by obligation" items={gaps} />}
    </div>}
  </section>
}
