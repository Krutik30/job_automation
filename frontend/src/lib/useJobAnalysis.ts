import { useCallback, useEffect, useRef, useState } from 'react'
import { analyzeJob, getAnalysisStatus, getJobAnalysis, type Analysis, type AnalysisStatusView } from '../api/jobs'

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms))
const inProgress = (s?: string | null) => s === 'pending' || s === 'running'

/** Button text while queued / analyzing. */
export function progressLabel(s: AnalysisStatusView | null): string {
  if (!s) return 'Queuing…'
  if (s.waiting_for_worker) return 'Waiting for an AI worker…'
  if (s.status === 'pending') return s.queue_position ? `Queued (${s.queue_position} ahead)…` : 'Queued…'
  return s.elapsed_seconds != null ? `Analyzing… ${s.elapsed_seconds}s` : 'Analyzing…'
}

/**
 * Stored analysis for one job plus "Analyze" with status polling.
 * `POST /jobs/{id}/analyze` only queues (202); this polls
 * `/analysis/status` until the worker finishes, then loads the result.
 * Polling stops when the job changes or the component unmounts.
 */
export function useJobAnalysis(jobId: string | null, initialStatus?: string | null, onFinished?: () => void) {
  const [analysis, setAnalysis] = useState<Analysis | null>(null)
  const [status, setStatus] = useState<AnalysisStatusView | null>(null)
  const [analyzing, setAnalyzing] = useState(false)
  const [error, setError] = useState('')
  const token = useRef<symbol | null>(null)
  const finished = useRef(onFinished)
  // Only the status at the moment a job is opened matters (list refreshes
  // must not reset the panel), so it is read through a ref.
  const startStatus = useRef(initialStatus)
  useEffect(() => {
    finished.current = onFinished
    startStatus.current = initialStatus
  }, [onFinished, initialStatus])

  const watch = useCallback(async (id: string, first?: AnalysisStatusView) => {
    const mine = Symbol('watch')
    token.current = mine
    const active = () => token.current === mine
    setAnalyzing(true)
    try {
      let s = first ?? (await getAnalysisStatus(id))
      let failures = 0
      while (inProgress(s.status)) {
        if (!active()) return
        setStatus(s)
        await sleep(Math.max(1000, s.poll_after_ms || 2000))
        if (!active()) return
        try {
          s = await getAnalysisStatus(id)
          failures = 0
        } catch (e) {
          if (++failures >= 5) throw e
        }
      }
      if (!active()) return
      setStatus(s)
      if (s.has_result) {
        const result = await getJobAnalysis(id)
        if (active()) setAnalysis(result)
      }
      if (s.status === 'failed' && active()) setError(s.error ? `Analysis failed: ${s.error}` : 'Analysis failed')
      finished.current?.()
    } catch (e) {
      if (active()) setError(e instanceof Error ? e.message : 'Could not check the analysis status')
    } finally {
      if (token.current === mine) {
        token.current = null
        setAnalyzing(false)
      }
    }
  }, [])

  // Load the stored analysis (and follow a running one) when the job changes.
  useEffect(() => {
    token.current = null
    setAnalysis(null)
    setStatus(null)
    setAnalyzing(false)
    setError('')
    if (!jobId) return
    let alive = true
    getJobAnalysis(jobId)
      .then((a) => alive && setAnalysis(a))
      .catch(() => {
        /* not analyzed yet */
      })
    if (inProgress(startStatus.current)) void watch(jobId)
    return () => {
      alive = false
      token.current = null
    }
  }, [jobId, watch])

  const analyze = useCallback(async () => {
    if (!jobId) return
    setError('')
    setAnalyzing(true)
    try {
      const queued = await analyzeJob(jobId)
      await watch(jobId, queued)
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Analysis failed')
      setAnalyzing(false)
    }
  }, [jobId, watch])

  return { analysis, status, analyzing, label: progressLabel(status), error, analyze }
}
