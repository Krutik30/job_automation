import { useEffect, useMemo, useState } from 'react'
import { searchJobs } from '../api/discovery'
import { sourceName, type Job } from '../api/jobs'
import { CITY_ALIASES, matchTier } from '../lib/format'

function count<T extends string>(items: T[]): Array<[T, number]> {
  const map = new Map<T, number>()
  for (const i of items) map.set(i, (map.get(i) ?? 0) + 1)
  return [...map.entries()].sort((a, b) => b[1] - a[1])
}

function Bars({ title, rows, empty, total }: { title: string; rows: Array<[string, number]>; empty: string; total?: number }) {
  const max = Math.max(1, ...rows.map(([, n]) => n))
  return (
    <section className="insight-card">
      <h2>{title}</h2>
      {rows.length === 0 ? (
        <p className="muted">{empty}</p>
      ) : (
        <ul className="bars">
          {rows.map(([label, n]) => (
            <li key={label}>
              <span className="bar-label">{label}</span>
              <span className="bar-track"><span className="bar-fill" style={{ width: `${(n / max) * 100}%` }} /></span>
              <span className="bar-value">{n}{total ? <small> ({Math.round((n / total) * 100)}%)</small> : null}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}

/** Market and skill-gap insights computed from your discovered jobs and
 *  their analyses (no external data, no estimates). */
export default function Insights() {
  const [jobs, setJobs] = useState<Job[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  useEffect(() => {
    let alive = true
    searchJobs({ sort: 'newest', limit: 500 })
      .then((list) => alive && setJobs(list))
      .catch((e) => alive && setError(e instanceof Error ? e.message : 'Could not load insights'))
      .finally(() => alive && setLoading(false))
    return () => {
      alive = false
    }
  }, [])

  const data = useMemo(() => {
    const analyzed = jobs.filter((j) => j.required_skills?.length)
    return {
      analyzed: analyzed.length,
      demand: count(analyzed.flatMap((j) => j.required_skills ?? [])).slice(0, 12),
      gaps: count(jobs.flatMap((j) => j.missing_skills ?? [])).slice(0, 12),
      tiers: count(jobs.map((j) => matchTier(j).label)),
      cities: count(
        jobs.flatMap((j) => {
          const loc = (j.location ?? '').toLowerCase()
          const hits = Object.entries(CITY_ALIASES).filter(([city, a]) => city !== 'Noida' && city !== 'Gurugram' && a.some((x) => loc.includes(x))).map(([c]) => c)
          return hits.length ? hits : [j.work_arrangement === 'remote' ? 'Remote' : loc ? 'Other / unspecified city' : 'Location not stated']
        }),
      ).slice(0, 10),
      sources: count(jobs.map((j) => sourceName(j.source))),
      funnel: [
        ['Discovered', jobs.length],
        ['Saved', jobs.filter((j) => j.status === 'shortlisted').length],
        ['Applied', jobs.filter((j) => j.status === 'applied').length],
        ['Closed', jobs.filter((j) => j.status === 'rejected').length],
      ] as Array<[string, number]>,
    }
  }, [jobs])

  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>Career insights</h1>
          <p className="muted">
            {loading ? 'Loading…' : `Based on your ${jobs.length} most recent jobs${jobs.length === 500 ? ' (latest 500)' : ''}; skill data from ${data.analyzed} analyzed jobs.`}
          </p>
        </div>
      </header>
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
      {!loading && (
        <div className="insight-grid">
          <Bars title="Most requested skills" rows={data.demand} empty="Analyze jobs to see which skills employers ask for." />
          <Bars title="Your skill gaps (required, no saved evidence)" rows={data.gaps} empty="No gaps found yet — or jobs are not analyzed." />
          <Bars title="Match quality" rows={data.tiers} total={jobs.length} empty="No jobs yet." />
          <Bars title="Where the jobs are" rows={data.cities} empty="No jobs yet." />
          <Bars title="Application funnel" rows={data.funnel} empty="No jobs yet." />
          <Bars title="Jobs by source" rows={data.sources} empty="No jobs yet." />
        </div>
      )}
      <p className="muted small">Skill gaps list required skills with no saved evidence — add evidence in Career Profile if you have the experience.</p>
    </div>
  )
}
