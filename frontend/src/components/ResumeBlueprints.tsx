import { useCallback, useEffect, useMemo, useState } from 'react'
import {
  DEFAULT_SETTINGS, SECTION_KEYS, SECTION_LABEL, blueprintInput, createBlueprint, deleteBlueprint, duplicateBlueprint,
  listBlueprints, updateBlueprint,
  type Blueprint, type BlueprintAssetType, type BlueprintInput, type BlueprintItem, type CompositionSettings, type SectionKey,
} from '../api/composition'
import { TAG_CATEGORY_LABEL, getLibrary, type Library } from '../api/library'
import { errorMessage } from '../lib/errors'
import { Badge, Busy, EmptyState, Notice } from './ui/Feedback'
import './CareerSelection.css'
import HelpLink from '../help/HelpLink'

/** Resume Blueprints: reusable defaults for a kind of resume (track,
 *  section order, limits, preferred/excluded records and tags, preferred
 *  wording angle). A job's career selection starts from a blueprint and can
 *  override every setting; blueprints never copy career records. */

const SUGGESTED = ['Backend Engineer Resume', 'Data Engineer Resume', 'Full Stack Developer Resume', 'Healthcare Software Engineer Resume']

function emptyInput(name = ''): BlueprintInput {
  return { ...DEFAULT_SETTINGS, section_order: [...DEFAULT_SETTINGS.section_order], name, description: null, track_id: null, is_default: false, archived: false, items: [] }
}

export default function ResumeBlueprints() {
  const [list, setList] = useState<Blueprint[] | null>(null)
  const [lib, setLib] = useState<Library | null>(null)
  const [editing, setEditing] = useState<{ id: string | null; input: BlueprintInput } | null>(null)
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')

  const reload = useCallback(async () => {
    try {
      const [b, l] = await Promise.all([listBlueprints(), getLibrary()])
      setList(b); setLib(l)
    } catch (e) { setError(errorMessage(e, 'Could not load Resume Blueprints')) }
  }, [])
  useEffect(() => { void reload() }, [reload])

  const run = async (label: string, fn: () => Promise<unknown>, done?: string) => {
    setBusy(label); setError(''); setNotice('')
    try { await fn(); await reload(); if (done) setNotice(done); return true }
    catch (e) { setError(errorMessage(e, `${label} failed`)); return false }
    finally { setBusy('') }
  }

  const trackName = useMemo(() => new Map((lib?.tracks ?? []).map((t) => [t.id, t.name])), [lib])
  const suggestions = useMemo(() => {
    const names = new Set((list ?? []).map((b) => b.name.toLowerCase()))
    const fromTracks = (lib?.tracks ?? []).filter((t) => !t.archived_at).map((t) => `${t.name} Resume`)
    return [...new Set([...fromTracks, ...SUGGESTED])].filter((n) => !names.has(n.toLowerCase())).slice(0, 5)
  }, [list, lib])

  const save = async () => {
    if (!editing) return
    const { id, input } = editing
    const ok = await run('Saving blueprint', () => (id ? updateBlueprint(id, input) : createBlueprint(input)), 'Blueprint saved. Jobs already selected keep their own settings until you change the blueprint there.')
    if (ok) setEditing(null)
  }
  const patch = (p: Partial<BlueprintInput>) => setEditing((e) => (e ? { ...e, input: { ...e.input, ...p } } : e))
  const setting = <K extends keyof CompositionSettings>(k: K, v: CompositionSettings[K]) => patch({ [k]: v } as Partial<BlueprintInput>)

  if (!list) return <section className="career-library"><h2>Resume Blueprints</h2>{error ? <Notice kind="error" onRetry={() => void reload()}>{error}</Notice> : <Busy label="Loading blueprints" />}</section>

  return <section className="career-library" aria-labelledby="bp-title">
    <div className="lib-head">
      <div>
        <h2 id="bp-title">Resume Blueprints <HelpLink article="resume-blueprints" /></h2>
        <p className="cs-hint">Defaults for a kind of resume. A job's career selection starts from a blueprint; you can override anything for that job.</p>
      </div>
      {!editing && <button type="button" className="rs-primary" onClick={() => setEditing({ id: null, input: emptyInput() })}>New blueprint</button>}
    </div>
    {busy && <Busy label={busy} />}
    {error && <Notice kind="error">{error}</Notice>}
    {notice && <Notice kind="success">{notice}</Notice>}

    {!editing && suggestions.length > 0 && <div className="lib-row"><span className="cs-hint">Start from:</span>
      {suggestions.map((n) => <button key={n} type="button" className="lib-chip" onClick={() => {
        const track = lib?.tracks.find((t) => `${t.name} Resume`.toLowerCase() === n.toLowerCase())
        setEditing({ id: null, input: { ...emptyInput(n), track_id: track?.id ?? null } })
      }}>+ {n}</button>)}
    </div>}

    {editing && lib && <BlueprintEditor input={editing.input} lib={lib} busy={!!busy} onPatch={patch} onSetting={setting}
      onSave={() => void save()} onCancel={() => setEditing(null)} isNew={!editing.id} />}

    {list.length === 0 && !editing && <EmptyState title="No blueprints yet">Create one per kind of role you apply for, e.g. a Backend Engineer Resume linked to your Backend Engineering track.</EmptyState>}
    {list.map((b) => <div key={b.id} className={`lib-asset ${b.archived_at ? 'cs-off' : ''}`}>
      <div className="lib-row">
        <b>{b.name}</b>
        {b.is_default && <Badge tone="brand">default</Badge>}
        {b.archived_at && <Badge>archived</Badge>}
        {b.track_id && <Badge tone="neutral">Track: {trackName.get(b.track_id) ?? '—'}</Badge>}
        <span className="cs-hint">{b.section_order.map((s) => SECTION_LABEL[s as SectionKey] ?? s).join(' → ')} · {b.target_pages} page(s) · {b.max_projects} projects · {b.items.length} preference(s)</span>
      </div>
      {b.description && <p className="cs-hint">{b.description}</p>}
      <div className="lib-row">
        <button type="button" className="rs-small" disabled={!!busy} onClick={() => setEditing({ id: b.id, input: blueprintInput(b) })}>Edit</button>
        <button type="button" className="rs-small" disabled={!!busy} onClick={() => void run('Duplicating', () => duplicateBlueprint(b.id), 'Copy created.')}>Duplicate</button>
        {!b.archived_at && !b.is_default && <button type="button" className="rs-small" disabled={!!busy}
          onClick={() => void run('Setting default', () => updateBlueprint(b.id, { ...blueprintInput(b), is_default: true }))}>Make default</button>}
        <button type="button" className="rs-small" disabled={!!busy}
          onClick={() => void run(b.archived_at ? 'Unarchiving' : 'Archiving', () => updateBlueprint(b.id, { ...blueprintInput(b), archived: !b.archived_at, is_default: false }))}>
          {b.archived_at ? 'Unarchive' : 'Archive'}</button>
        <button type="button" className="rs-small" disabled={!!busy} onClick={() => {
          if (window.confirm(`Delete the blueprint "${b.name}"? Job selections and resumes made with it keep their own settings.`)) void run('Deleting', () => deleteBlueprint(b.id))
        }}>Delete</button>
      </div>
    </div>)}
  </section>
}

function BlueprintEditor({ input, lib, busy, isNew, onPatch, onSetting, onSave, onCancel }: {
  input: BlueprintInput; lib: Library; busy: boolean; isNew: boolean
  onPatch: (p: Partial<BlueprintInput>) => void
  onSetting: <K extends keyof CompositionSettings>(k: K, v: CompositionSettings[K]) => void
  onSave: () => void; onCancel: () => void
}) {
  const pref = (type: BlueprintAssetType, id: string) => input.items.find((i) => i.asset_type === type && i.asset_id === id)?.preference ?? ''
  const setPref = (type: BlueprintAssetType, id: string, value: string) => {
    const items: BlueprintItem[] = input.items.filter((i) => !(i.asset_type === type && i.asset_id === id))
    if (value === 'prefer' || value === 'exclude') items.push({ asset_type: type, asset_id: id, preference: value })
    onPatch({ items })
  }
  const order = input.section_order
  const moveSection = (i: number, dir: -1 | 1) => {
    const next = [...order]
    const t = i + dir
    if (t < 0 || t >= next.length) return
    ;[next[i], next[t]] = [next[t], next[i]]
    onSetting('section_order', next)
  }
  const num = (k: 'max_experiences' | 'max_bullets_per_experience' | 'max_projects' | 'max_skills' | 'target_pages', min: number, max: number, label: string) =>
    <label className="cs-num">{label}<input type="number" min={min} max={max} value={input[k]}
      onChange={(e) => onSetting(k, Math.max(min, Math.min(max, Number(e.target.value) || min)))} /></label>
  const prefList = (type: BlueprintAssetType, title: string, rows: Array<{ id: string; label: string }>) => rows.length > 0 && <details>
    <summary>{title} ({input.items.filter((i) => i.asset_type === type).length} set)</summary>
    <ul className="lib-track-list">{rows.map((r) => <li key={r.id}>
      <span>{r.label}</span>
      <select aria-label={`Preference for ${r.label}`} value={pref(type, r.id)} onChange={(e) => setPref(type, r.id, e.target.value)}>
        <option value="">No preference</option><option value="prefer">Prefer</option><option value="exclude">Exclude</option>
      </select>
    </li>)}</ul>
  </details>
  const assets = (t: string) => lib.assets.filter((a) => a.asset_type === t).map((a) => ({ id: a.id, label: a.subtitle ? `${a.title} — ${a.subtitle}` : a.title }))

  return <div className="lib-tools">
    <p className="lib-tools-title">{isNew ? 'New blueprint' : 'Edit blueprint'}</p>
    <div className="lib-row">
      <input aria-label="Blueprint name" maxLength={80} value={input.name} placeholder="e.g. Backend Engineer Resume" onChange={(e) => onPatch({ name: e.target.value })} />
      <select aria-label="Career track" value={input.track_id ?? ''} onChange={(e) => onPatch({ track_id: e.target.value || null })}>
        <option value="">No career track</option>
        {lib.tracks.filter((t) => !t.archived_at || t.id === input.track_id).map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
      </select>
    </div>
    <div className="lib-row"><textarea aria-label="Description" rows={2} maxLength={2000} value={input.description ?? ''} placeholder="What this resume is for (optional)"
      onChange={(e) => onPatch({ description: e.target.value || null })} /></div>

    <div>
      <p className="lib-tools-title">Sections (in order)</p>
      <ol className="cs-sections">{order.map((sec, i) => <li key={sec}>{SECTION_LABEL[sec]}
        <span className="cs-order">
          <button type="button" aria-label="Move up" disabled={i === 0} onClick={() => moveSection(i, -1)}>↑</button>
          <button type="button" aria-label="Move down" disabled={i === order.length - 1} onClick={() => moveSection(i, 1)}>↓</button>
          <button type="button" aria-label={`Remove ${SECTION_LABEL[sec]}`} onClick={() => onSetting('section_order', order.filter((s) => s !== sec))}>✕</button>
        </span></li>)}</ol>
      {SECTION_KEYS.filter((k) => !order.includes(k)).map((k) => <button key={k} type="button" className="rs-small" onClick={() => onSetting('section_order', [...order, k])}>+ {SECTION_LABEL[k]}</button>)}
    </div>
    <div className="cs-nums">
      {num('target_pages', 1, 3, 'Target pages')}
      {num('max_experiences', 1, 20, 'Roles')}
      {num('max_bullets_per_experience', 1, 15, 'Bullets per role')}
      {num('max_projects', 0, 10, 'Projects')}
      {num('max_skills', 0, 60, 'Skills')}
    </div>
    <label className="cs-option">Preferred wording angle
      <input type="text" maxLength={80} value={input.preferred_angle ?? ''} placeholder="e.g. Backend" onChange={(e) => onSetting('preferred_angle', e.target.value || null)} /></label>
    <label className="cs-option"><input type="checkbox" checked={input.use_approved_variants} onChange={(e) => onSetting('use_approved_variants', e.target.checked)} /> Use approved wordings when they fit</label>
    <label className="cs-option"><input type="checkbox" checked={input.ai_tailoring} onChange={(e) => onSetting('ai_tailoring', e.target.checked)} /> Let the AI reword selected lines (never approved wordings; never new facts)</label>
    <label className="cs-option"><input type="checkbox" checked={input.is_default} disabled={input.archived} onChange={(e) => onPatch({ is_default: e.target.checked })} /> Default blueprint</label>

    <p className="lib-tools-title">Preferences (hints for recommendations, not filters)</p>
    {prefList('project', 'Projects', assets('project'))}
    {prefList('experience', 'Employment', assets('experience'))}
    {prefList('skill', 'Skills', assets('skill'))}
    {prefList('tag', 'Tags', lib.tags.map((t) => ({ id: t.id, label: `${t.name} (${TAG_CATEGORY_LABEL[t.category]})` })))}

    <div className="lib-row">
      <button type="button" className="rs-primary" disabled={busy || !input.name.trim()} onClick={onSave}>Save blueprint</button>
      <button type="button" className="rs-small" disabled={busy} onClick={onCancel}>Cancel</button>
    </div>
  </div>
}
