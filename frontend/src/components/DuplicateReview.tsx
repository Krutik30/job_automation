import { useCallback, useEffect, useState } from 'react'
import { decideDuplicate, listDuplicates, type DuplicateCandidate, type JobBrief } from '../api/discoveryIntel'
import { REGION_LABEL, sourceName } from '../api/jobs'
import { relative, safeUrl } from '../lib/format'
import { Busy, EmptyState, Notice } from './ui/Feedback'
import HelpLink from '../help/HelpLink'

/** Possible duplicates: nothing is merged automatically. Confirming hides
 *  one job (kept with its sources and history; reversible); dismissing
 *  keeps both as separate vacancies. */
export default function DuplicateReview({ onChanged }: { onChanged: () => void }) {
  const [status, setStatus] = useState<'pending' | 'confirmed' | 'dismissed'>('pending')
  const [list, setList] = useState<DuplicateCandidate[] | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState('')

  const load = useCallback(async () => {
    try {
      setList(await listDuplicates(status))
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load suggestions')
    }
  }, [status])
  useEffect(() => { void load() }, [load])

  async function act(id: string, decision: Parameters<typeof decideDuplicate>[1]) {
    setBusy(id)
    try {
      await decideDuplicate(id, decision)
      await load()
      onChanged()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not save the decision')
    } finally {
      setBusy('')
    }
  }

  const brief = (j: JobBrief) => {
    const url = safeUrl(j.job_url)
    return (
      <div className="dup-job">
        <strong>{j.title}</strong> — {j.company}
        <div className="muted small">
          {j.location ?? 'Location not stated'}{j.region ? ` · ${REGION_LABEL[j.region]}` : ''} · via {sourceName(j.source)}
          {j.source_count > 1 ? ` +${j.source_count - 1}` : ''} · found {relative(j.first_seen_at)}
        </div>
        <p className="small">{j.description_preview}{j.description_preview.length >= 280 ? '…' : ''}</p>
        {url && <a className="small" href={url} target="_blank" rel="noopener noreferrer">Original posting ↗</a>}
      </div>
    )
  }

  return (
    <section className="dup-review">
      <p className="muted small">
        These listings look alike but were not merged, because a company can have several genuine openings with the same title.
        Decide for each pair. <HelpLink article="deduplication">How duplicates are detected</HelpLink>
      </p>
      <div className="tabs" role="tablist">
        {(['pending', 'confirmed', 'dismissed'] as const).map((s) => (
          <button key={s} role="tab" aria-selected={status === s} className={`tab ${status === s ? 'active' : ''}`} onClick={() => setStatus(s)}>
            {s === 'pending' ? 'To review' : s === 'confirmed' ? 'Confirmed duplicates' : 'Separate vacancies'}
          </button>
        ))}
      </div>
      {error && <Notice kind="error" onRetry={() => void load()}>{error}</Notice>}
      {!list ? <Busy label="Loading" /> : list.length === 0 ? (
        <EmptyState title={status === 'pending' ? 'Nothing to review' : 'None yet'}>Possible duplicates appear here when discovery finds look-alike listings.</EmptyState>
      ) : (
        <ul className="dup-list">
          {list.map((c) => (
            <li key={c.id} className="review-card">
              <p className="small"><strong>Similarity {Math.round(c.score * 100)}%</strong> · {c.reasons.join(', ')}</p>
              <div className="dup-pair">{brief(c.job)}{brief(c.other)}</div>
              <div className="row">
                {c.status === 'pending' ? (
                  <>
                    <button className="btn btn-secondary btn-sm" disabled={busy === c.id} onClick={() => void act(c.id, { decision: 'confirm', keep: c.other.id })}>Same job — keep the first found</button>
                    <button className="btn btn-secondary btn-sm" disabled={busy === c.id} onClick={() => void act(c.id, { decision: 'confirm', keep: c.job.id })}>Same job — keep the newer</button>
                    <button className="btn btn-ghost btn-sm" disabled={busy === c.id} onClick={() => void act(c.id, { decision: 'dismiss' })}>Different vacancies</button>
                  </>
                ) : (
                  <button className="btn btn-ghost btn-sm" disabled={busy === c.id} onClick={() => void act(c.id, { decision: 'reopen' })}>Undo</button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}
