import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  SECTION_KEYS, SECTION_LABEL, analyzeSelection, getSelection, listBlueprints, restoreSelection, saveSelection,
  type AnalyzeInput, type Blueprint, type CompositionSettings, type ItemChoice, type Requirement, type SectionKey,
  type SelectionItem, type SelectionView,
} from '../api/composition'
import { getLibrary, type Track } from '../api/library'
import { errorMessage } from '../lib/errors'
import { Badge, Busy, EmptyState, Notice } from './ui/Feedback'
import './CareerSelection.css'
import HelpLink from '../help/HelpLink'

/** Job-specific career selection: the job's requirements, the recommended
 *  evidence from the Career Library with the reason for each
 *  recommendation, and full user control (include/exclude, order, approved
 *  wording, sections and limits) before Resume Studio composes the resume.
 *  The selection references career records; nothing is copied. */

interface Props {
  jobId: string
  /** Called with the saved selection (null when there is none yet). */
  onChange?: (view: SelectionView | null) => void
}

interface Choice { included: boolean; variant_id: string | null; position: number; include_description?: boolean }

const itemKey = (i: { asset_type: string; asset_id: string }) => `${i.asset_type}:${i.asset_id}`
const SUPPORT_LABEL: Record<Requirement['support'], string> = { strong: 'Shown in your records', partial: 'Weak evidence', missing: 'Missing — will not be claimed' }
const SUPPORT_TONE: Record<Requirement['support'], 'ok' | 'warn' | 'bad'> = { strong: 'ok', partial: 'warn', missing: 'bad' }
const ORIGIN_LABEL: Record<SelectionItem['origin'], string> = { recommended: 'Recommended', blueprint: 'Blueprint', user: 'Your choice' }

function baseChoice(i: SelectionItem): Choice {
  return { included: i.included, variant_id: i.variant_id ?? null, position: i.position, include_description: i.options.include_description }
}

export default function CareerSelection({ jobId, onChange }: Props) {
  const [view, setView] = useState<SelectionView | null>(null)
  const [loaded, setLoaded] = useState(false)
  const [choices, setChoices] = useState<Record<string, Choice>>({})
  const [settings, setSettings] = useState<CompositionSettings | null>(null)
  const [blueprints, setBlueprints] = useState<Blueprint[]>([])
  const [tracks, setTracks] = useState<Track[]>([])
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [hideExcluded, setHideExcluded] = useState(false)
  const [open, setOpen] = useState<Record<string, boolean>>({})
  const changeRef = useRef(onChange)
  useEffect(() => { changeRef.current = onChange }, [onChange])

  const show = useCallback((v: SelectionView | null) => {
    setView(v); setChoices({}); setSettings(null)
    changeRef.current?.(v)
  }, [])

  useEffect(() => {
    let stale = false
    setLoaded(false); setError(''); setNotice('')
    getSelection(jobId)
      .then((v) => { if (!stale) show(v) })
      .catch((e) => { if (!stale) setError(errorMessage(e, 'Could not load the career selection')) })
      .finally(() => { if (!stale) setLoaded(true) })
    return () => { stale = true }
  }, [jobId, show])

  useEffect(() => {
    listBlueprints().then(setBlueprints).catch(() => setBlueprints([]))
    getLibrary().then((l) => setTracks(l.tracks.filter((t) => !t.archived_at))).catch(() => setTracks([]))
  }, [])

  const dirty = Object.keys(choices).length > 0 || settings !== null
  const current = settings ?? view?.settings ?? null

  const run = useCallback(async (label: string, fn: () => Promise<SelectionView>, done?: string) => {
    setBusy(label); setError(''); setNotice('')
    try { show(await fn()); if (done) setNotice(done) }
    catch (e) { setError(errorMessage(e, `${label} failed`)) }
    finally { setBusy('') }
  }, [show])

  const confirmDiscard = () => !dirty || window.confirm('Discard your unsaved selection changes?')
  const analyze = (input: AnalyzeInput, label = 'Analysing the job against your Career Library') => {
    if (!confirmDiscard()) return
    // Unsaved settings go with a re-analysis, but not with a blueprint change
    // (the new blueprint's settings apply then).
    const body: AnalyzeInput = 'settings' in input ? input : { ...input, settings: settings ?? undefined }
    void run(label, () => analyzeSelection(jobId, body),
      'Recommendations updated. Your own choices were kept.')
  }
  const restore = () => {
    if (!window.confirm('Replace your choices for this job with the recommendations?')) return
    void run('Restoring recommendations', () => restoreSelection(jobId), 'Recommendations restored.')
  }
  const save = () => {
    if (!view) return
    const items: ItemChoice[] = view.items.filter((i) => choices[itemKey(i)]).map((i) => {
      const c = choices[itemKey(i)]
      return {
        asset_type: i.asset_type, asset_id: i.asset_id, included: c.included, variant_id: c.variant_id, position: c.position,
        ...(c.include_description === undefined ? {} : { options: { include_description: c.include_description } }),
      }
    })
    void run('Saving selection', () => saveSelection(jobId, { revision: view.revision, settings: settings ?? undefined, items }),
      'Selection saved. Generate the resume to use it.')
  }

  const eff = useCallback((i: SelectionItem): Choice => choices[itemKey(i)] ?? baseChoice(i), [choices])
  const change = (i: SelectionItem, patch: Partial<Choice>) =>
    setChoices((c) => ({ ...c, [itemKey(i)]: { ...(c[itemKey(i)] ?? baseChoice(i)), ...patch } }))
  /** Move an item among its siblings and renumber their positions. */
  const move = (siblings: SelectionItem[], index: number, dir: -1 | 1) => {
    const target = index + dir
    if (target < 0 || target >= siblings.length) return
    const order = [...siblings]
    ;[order[index], order[target]] = [order[target], order[index]]
    setChoices((c) => {
      const next = { ...c }
      order.forEach((s, pos) => { next[itemKey(s)] = { ...(next[itemKey(s)] ?? baseChoice(s)), position: pos } })
      return next
    })
  }

  const sorted = useCallback((list: SelectionItem[]) => [...list].sort((a, b) => eff(a).position - eff(b).position), [eff])
  const of = useCallback((type: SelectionItem['asset_type'], parent?: string) =>
    sorted((view?.items ?? []).filter((i) => i.asset_type === type && (parent === undefined || i.parent_id === parent))), [view, sorted])
  const reqs = useMemo(() => new Map((view?.requirements ?? []).map((r) => [r.key, r])), [view])
  const covered = useMemo(() => {
    const keys = new Set<string>()
    for (const i of view?.items ?? []) if (eff(i).included && i.available) i.requirement_keys.forEach((k) => keys.add(k))
    return keys
  }, [view, eff])

  if (!loaded) return <Busy label="Loading the career selection" />
  if (!view) {
    return <div className="cs">
      {error && <Notice kind="error">{error}</Notice>}
      <EmptyState title="No career selection for this job yet"
        action={<button type="button" className="rs-primary" disabled={!!busy} onClick={() => analyze({})}>Analyse job and recommend evidence</button>}>
        The job's requirements are compared with your Career Library. You then choose which employment lines, projects and skills go into this job's resume.
      </EmptyState>
      {busy && <Busy label={busy} />}
    </div>
  }

  const s = view.summary
  const supported = view.requirements.filter((r) => r.support !== 'missing')
  const liveCovered = supported.filter((r) => covered.has(r.key)).length
  const supports = (i: SelectionItem) => i.requirement_keys.map((k) => reqs.get(k)).filter((r): r is Requirement => !!r)

  const why = (item: SelectionItem) => {
    const k = itemKey(item)
    return <>
      <button type="button" className="link" onClick={() => setOpen((o) => ({ ...o, [k]: !o[k] }))} aria-expanded={!!open[k]}>
        {open[k] ? 'Hide reasons' : 'Why?'}
      </button>
      {open[k] && <div className="cs-why">
        <ul>{item.reasons.map((r, n) => <li key={n}>{r.text}{r.points ? <small> (+{r.points})</small> : null}</li>)}</ul>
        {supports(item).length > 0 && <p><b>Supports:</b> {supports(item).map((r) => r.text).join(', ')}</p>}
        {item.evidence.length > 0 && <p><b>Evidence:</b> {item.evidence.map((e) => e.title).join('; ')}</p>}
        {item.tags.length > 0 && <p><b>Tags:</b> {item.tags.join(', ')} <small>(hints, not proof)</small></p>}
      </div>}
    </>
  }

  const meta = (item: SelectionItem) => {
    const c = eff(item)
    return <span className="cs-meta">
      <Badge tone="neutral" title="Relevance points for ordering — not a hiring probability">{item.score} pts</Badge>
      {item.recommended !== c.included && <Badge tone="warn" title={item.recommended ? 'Recommended, but you excluded it' : 'Not recommended, but you included it'}>changed</Badge>}
      <Badge tone={item.origin === 'user' ? 'brand' : 'neutral'}>{ORIGIN_LABEL[item.origin]}</Badge>
      {item.learning && <Badge tone="warn" title="Marked learning or interested in a search profile">learning</Badge>}
      {!item.available && <Badge tone="bad">no longer available</Badge>}
    </span>
  }

  const order = (list: SelectionItem[], index: number) => <span className="cs-order">
    <button type="button" aria-label="Move up" disabled={index === 0} onClick={() => move(list, index, -1)}>↑</button>
    <button type="button" aria-label="Move down" disabled={index === list.length - 1} onClick={() => move(list, index, 1)}>↓</button>
  </span>

  const renderLines = (parent: SelectionItem) => {
    const lines = of('contribution', parent.asset_id)
    const visible = lines.filter((l) => !hideExcluded || eff(l).included)
    if (lines.length === 0) return <p className="cs-hint">No contributions recorded for this record; its description is used.</p>
    return <ol className="cs-lines">{visible.map((l) => {
      const c = eff(l)
      const index = lines.indexOf(l)
      const variant = l.variants.find((v) => v.id === c.variant_id)
      return <li key={l.asset_id} className={c.included ? '' : 'cs-off'}>
        <label className="cs-line">
          <input type="checkbox" checked={c.included} disabled={!l.available} onChange={(e) => change(l, { included: e.target.checked })} />
          <span className="cs-text">{variant ? variant.text : l.text ?? l.label}</span>
        </label>
        <div className="cs-row">
          {l.variants.length > 0 && <select aria-label="Wording" value={c.variant_id ?? ''} onChange={(e) => change(l, { variant_id: e.target.value || null })}>
            <option value="">Original wording</option>
            {l.variants.map((v) => <option key={v.id} value={v.id}>Approved: {v.angle}</option>)}
          </select>}
          {variant && <small className="cs-hint">Original: {l.text}</small>}
          {meta(l)}{order(lines, index)}{why(l)}
        </div>
      </li>
    })}</ol>
  }

  const records = (type: 'experience' | 'project', title: string) => {
    const list = of(type)
    if (list.length === 0) return null
    return <section className="cs-section">
      <h4>{title}</h4>
      {list.filter((r) => !hideExcluded || eff(r).included).map((r) => {
        const c = eff(r)
        return <div key={r.asset_id} className={`cs-record ${c.included ? '' : 'cs-off'}`}>
          <div className="cs-row">
            <label className="cs-line">
              <input type="checkbox" checked={c.included} disabled={!r.available} onChange={(e) => change(r, { included: e.target.checked })} />
              <span><b>{r.label}</b>{r.detail ? <span className="cs-hint"> · {r.detail}</span> : null}</span>
            </label>
            {meta(r)}{order(list, list.indexOf(r))}{why(r)}
          </div>
          {c.included && <>
            <label className="cs-option">
              <input type="checkbox" checked={c.include_description ?? true} onChange={(e) => change(r, { include_description: e.target.checked })} />
              Also use the record's description
            </label>
            {renderLines(r)}
          </>}
        </div>
      })}
    </section>
  }

  const simple = (type: 'skill' | 'education' | 'certification', title: string) => {
    const list = of(type)
    if (list.length === 0) return null
    return <section className="cs-section">
      <h4>{title}</h4>
      <div className={type === 'skill' ? 'cs-chips' : 'cs-list'}>
        {list.filter((i) => !hideExcluded || eff(i).included).map((i) => {
          const c = eff(i)
          return <label key={i.asset_id} className={`${type === 'skill' ? 'cs-chip' : 'cs-line'} ${c.included ? 'on' : 'cs-off'}`}
            title={i.reasons.map((r) => r.text).join('\n')}>
            <input type="checkbox" checked={c.included} disabled={!i.available || (i.learning && !c.included)}
              title={i.learning ? 'Marked learning or interested in a search profile: not presented as a demonstrated skill' : undefined}
              onChange={(e) => change(i, { included: e.target.checked })} />
            {i.label}{i.detail && type !== 'skill' ? <span className="cs-hint"> · {i.detail}</span> : null}
            {i.requirement_keys.length > 0 && <span className="cs-match" title="Asked for by the job">★</span>}
            {i.learning && <small> (learning)</small>}
          </label>
        })}
      </div>
    </section>
  }

  const setOrder = (order: SectionKey[]) => current && setSettings({ ...current, section_order: order })
  const toggleSection = (sec: SectionKey) => {
    if (!current) return
    const has = current.section_order.includes(sec)
    setOrder(has ? current.section_order.filter((x) => x !== sec) : [...current.section_order, sec])
  }
  const moveSection = (index: number, dir: -1 | 1) => {
    if (!current) return
    const order = [...current.section_order]
    const target = index + dir
    if (target < 0 || target >= order.length) return
    ;[order[index], order[target]] = [order[target], order[index]]
    setOrder(order)
  }
  type NumField = 'target_pages' | 'max_experiences' | 'max_bullets_per_experience' | 'max_projects' | 'max_skills'
  const num = (field: NumField, min: number, max: number, label: string) => current && <label className="cs-num">
    {label}
    <input type="number" min={min} max={max} value={current[field]}
      onChange={(e) => setSettings({ ...current, [field]: Math.max(min, Math.min(max, Number(e.target.value) || min)) } as CompositionSettings)} />
  </label>

  return <div className="cs">
    <div className="cs-summary">
      <div>
        <span className="cs-kpi-label">Job Fit (job analysis)</span>
        <b>{view.job_fit ? `${view.job_fit.fit_score ?? '—'} · ${view.job_fit.fit_label}` : 'Not analysed'}</b>
        <small>How well your career evidence matches the role.</small>
      </div>
      <div>
        <span className="cs-kpi-label">Required evidence</span>
        <b>{s.required_strong} strong · {s.required_partial} weak · {s.required_missing} missing</b>
        <small>of {s.required_total} required; {s.preferred_supported}/{s.preferred_total} preferred supported.</small>
      </div>
      <div>
        <span className="cs-kpi-label">This selection shows</span>
        <b>{liveCovered}/{supported.length} supported requirements</b>
        <small>Resume Readiness is measured after generation.</small>
      </div>
    </div>

    <div className="cs-toolbar">
      <label>Blueprint
        <select value={view.blueprint_id ?? ''} disabled={!!busy} onChange={(e) => analyze({ blueprint_id: e.target.value || null, settings: undefined })}>
          <option value="">No blueprint</option>
          {blueprints.filter((b) => !b.archived_at || b.id === view.blueprint_id).map((b) => <option key={b.id} value={b.id}>{b.name}{b.is_default ? ' (default)' : ''}</option>)}
        </select>
      </label>
      <label>Career track
        <select value={view.track_id ?? ''} disabled={!!busy} onChange={(e) => analyze({ track_id: e.target.value || null })}>
          <option value="">No track</option>
          {tracks.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
        </select>
      </label>
      <button type="button" className="rs-secondary" disabled={!!busy} onClick={() => analyze({})} title="Recompute recommendations; your own choices are kept">Re-analyse</button>
      <button type="button" className="rs-small" disabled={!!busy} onClick={() => analyze({ reanalyze_jd: true }, 'Reading the job description again')}>Re-read job description</button>
      <button type="button" className="rs-small" disabled={!!busy} onClick={restore}>Restore recommendations</button>
      <label className="cs-option"><input type="checkbox" checked={hideExcluded} onChange={(e) => setHideExcluded(e.target.checked)} /> Hide excluded</label>
      <button type="button" className="rs-primary" disabled={!dirty || !!busy} onClick={save}>{dirty ? 'Save selection' : 'Saved'}</button>
    </div>
    {view.blueprint_hint && <p className="cs-hint">Suggested blueprint: <b>{view.blueprint_hint.name}</b> — {view.blueprint_hint.reason}.{' '}
      <button type="button" className="link" disabled={!!busy} onClick={() => analyze({ blueprint_id: view.blueprint_hint?.id, settings: undefined })}>Use it</button></p>}
    {busy && <Busy label={busy} />}
    {error && <Notice kind="error">{error}</Notice>}
    {notice && <Notice kind="success">{notice}</Notice>}
    {view.warnings.map((w, i) => <Notice key={i} kind="warning">{w}</Notice>)}

    <div className="cs-grid">
      <aside className="cs-requirements">
        <h4>A. Job requirements <HelpLink article="career-intelligence">What counts as evidence</HelpLink></h4>
        {view.jd_analysis && <p className="cs-hint">{view.jd_analysis.source === 'ai' ? `Analysed by AI (${view.jd_analysis.model ?? 'model'})` : 'Rules-based analysis'} · {view.jd_analysis.target_role}</p>}
        {(['strong', 'partial', 'missing'] as const).map((level) => {
          const list = view.requirements.filter((r) => r.support === level)
          if (list.length === 0) return null
          return <div key={level} className="cs-req-group">
            <h5><Badge tone={SUPPORT_TONE[level]}>{SUPPORT_LABEL[level]}</Badge></h5>
            <ul>{list.map((r) => <li key={r.key} title={r.explanation}>
              <span className={covered.has(r.key) ? 'cs-shown' : ''}>{r.text}</span>{' '}
              <small>{r.importance} · {r.kind}{r.learning ? ' · learning' : ''}{level !== 'missing' && !covered.has(r.key) ? ' · not in this selection' : ''}</small>
              <div className="cs-hint">{r.explanation}</div>
              {(view.semantic_evidence ?? []).filter((x) => x.requirement_key === r.key).slice(0, 2).map((x) => {
                const it = view.items.find((i) => i.asset_id === x.entity_id)
                return it ? (
                  <div key={x.entity_id} className="cs-semantic" title={x.note}>
                    Possibly related ({Math.round(x.similarity * 100)}% by meaning): {it.text ?? it.label} — include it only if it really shows this.
                  </div>
                ) : null
              })}
            </li>)}</ul>
          </div>
        })}
        {s.do_not_claim.length > 0 && <Notice kind="warning" title="Evidence gaps — will not be claimed">
          {s.do_not_claim.join(', ')}. These lower Job Fit, not Resume Readiness. Add evidence to your Career Library only if it is true.
        </Notice>}
      </aside>

      <div className="cs-evidence">
        <h4>B. Recommended career evidence <HelpLink article="resume-selections">How selections work</HelpLink></h4>
        <p className="cs-hint">Tick what this job's resume should contain and use ↑↓ to order it. Only approved wordings can replace an original line. Points order the list; they are not a probability.</p>
        {records('experience', 'Employment')}
        {records('project', 'Projects')}
        {simple('skill', 'Skills')}
        {simple('education', 'Education')}
        {simple('certification', 'Certifications')}

        {current && <details className="cs-settings">
          <summary>C. Sections and length{settings ? ' (unsaved)' : ''}</summary>
          <ol className="cs-sections">{current.section_order.map((sec, i) => <li key={sec}>
            {SECTION_LABEL[sec]}
            <span className="cs-order">
              <button type="button" aria-label="Move up" disabled={i === 0} onClick={() => moveSection(i, -1)}>↑</button>
              <button type="button" aria-label="Move down" disabled={i === current.section_order.length - 1} onClick={() => moveSection(i, 1)}>↓</button>
              <button type="button" aria-label={`Remove ${SECTION_LABEL[sec]}`} onClick={() => toggleSection(sec)}>✕</button>
            </span>
          </li>)}</ol>
          {SECTION_KEYS.filter((k) => !current.section_order.includes(k)).map((k) =>
            <button key={k} type="button" className="rs-small" onClick={() => toggleSection(k)}>+ {SECTION_LABEL[k]}</button>)}
          <div className="cs-nums">
            {num('target_pages', 1, 3, 'Target pages')}
            {num('max_experiences', 1, 20, 'Roles')}
            {num('max_bullets_per_experience', 1, 15, 'Bullets per role')}
            {num('max_projects', 0, 10, 'Projects')}
            {num('max_skills', 0, 60, 'Skills')}
          </div>
          <label className="cs-option"><input type="checkbox" checked={current.use_approved_variants}
            onChange={(e) => setSettings({ ...current, use_approved_variants: e.target.checked })} /> Prefer approved wordings</label>
          <label className="cs-option">Preferred wording angle
            <input type="text" maxLength={80} value={current.preferred_angle ?? ''} placeholder="e.g. Backend"
              onChange={(e) => setSettings({ ...current, preferred_angle: e.target.value || null })} /></label>
          <label className="cs-option"><input type="checkbox" checked={current.ai_tailoring}
            onChange={(e) => setSettings({ ...current, ai_tailoring: e.target.checked })} /> Let the AI reword selected lines (never approved wordings; never new facts)</label>
          <p className="cs-hint">Limits shape the recommendations: save, then Re-analyse to apply them. Your own choices are kept.</p>
        </details>}
      </div>
    </div>
  </div>
}
