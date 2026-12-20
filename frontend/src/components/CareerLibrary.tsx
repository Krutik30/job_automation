import { useCallback, useEffect, useMemo, useState } from 'react'
import {
  TAG_CATEGORY_LABEL, createContribution, createTrack, deleteContribution, deleteTag, deleteTrack, getLibrary,
  updateContribution, updateTag, updateTrack,
  type AssetSummary, type AssetType, type Contribution, type Library,
} from '../api/library'
import { errorMessage } from '../lib/errors'
import { AssetChips, AssetTools, VariantsPanel } from './LibraryTools'
import { Badge, Busy, EmptyState, Notice } from './ui/Feedback'
import './CareerLibrary.css'
import HelpLink from '../help/HelpLink'

/** Career Library: the Master Career Profile organised into reusable
 *  assets. Employment and projects expand into individually selectable
 *  contributions; any asset can be tagged, placed in several Career Tracks
 *  and linked to evidence. Everything here references the profile records —
 *  nothing is copied, and the original facts are only edited by the user. */

const SECTIONS: Array<{ type: AssetSummary['asset_type']; title: string }> = [
  { type: 'experience', title: 'Employment' }, { type: 'project', title: 'Projects' }, { type: 'skill', title: 'Skills' },
  { type: 'education', title: 'Education' }, { type: 'certification', title: 'Certifications' }, { type: 'evidence', title: 'Evidence' },
]
const SOURCE: Record<Contribution['source'], string> = { manual: 'Added here', profile: 'From profile form', import: 'Imported from resume', migrated: 'From earlier achievements' }
const year = (d?: string | null) => (d ? d.slice(0, 7) : '')

export default function CareerLibrary() {
  const [lib, setLib] = useState<Library | null>(null)
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const [trackFilter, setTrackFilter] = useState('')
  const [tagFilter, setTagFilter] = useState('')
  const [search, setSearch] = useState('')
  const [showArchived, setShowArchived] = useState(false)
  const [open, setOpen] = useState<Record<string, boolean>>({})
  const [tools, setTools] = useState<string | null>(null)
  const [newTrack, setNewTrack] = useState('')
  const [newText, setNewText] = useState<Record<string, string>>({})
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null)

  const reload = useCallback(() => getLibrary().then(setLib).catch((e) => setError(errorMessage(e, 'Could not load the Career Library'))), [])
  useEffect(() => { void reload() }, [reload])

  const run = useCallback((label: string, fn: () => Promise<unknown>) => {
    setBusy(label); setError('')
    void fn().then(() => reload()).catch((e) => setError(errorMessage(e, `${label} failed`))).finally(() => setBusy(''))
  }, [reload])

  const linked = useCallback((type: AssetType, id: string) => {
    if (!lib) return true
    const inTrack = !trackFilter || lib.track_items.some((l) => l.target_id === trackFilter && l.asset_type === type && l.asset_id === id)
    const hasTag = !tagFilter || lib.tag_links.some((l) => l.target_id === tagFilter && l.asset_type === type && l.asset_id === id)
    return inTrack && hasTag
  }, [lib, trackFilter, tagFilter])

  const view = useMemo(() => {
    if (!lib) return []
    const q = search.trim().toLowerCase()
    return SECTIONS.map((s) => ({
      ...s,
      items: lib.assets.filter((a) => a.asset_type === s.type).map((a) => {
        const contributions = lib.contributions
          .filter((c) => (c.experience_id ?? c.project_id) === a.id && (showArchived || !c.archived_at))
          .filter((c) => linked('contribution', c.id) || linked(a.asset_type, a.id))
          .filter((c) => !q || c.text.toLowerCase().includes(q) || `${a.title} ${a.subtitle ?? ''}`.toLowerCase().includes(q))
        const selfMatch = linked(a.asset_type, a.id) && (!q || `${a.title} ${a.subtitle ?? ''} ${a.detail ?? ''}`.toLowerCase().includes(q))
        return { asset: a, contributions, visible: selfMatch || contributions.length > 0 }
      }).filter((x) => x.visible),
    }))
  }, [lib, search, showArchived, linked])

  if (!lib) return error ? <Notice kind="error" onRetry={() => void reload()}>{error}</Notice> : <Busy label="Loading the Career Library" />

  const activeTracks = lib.tracks.filter((t) => !t.archived_at)
  const missingSuggestions = lib.suggested_tracks.filter((s) => !lib.tracks.some((t) => t.name.toLowerCase() === s.toLowerCase()))
  const filtering = !!(trackFilter || tagFilter || search.trim())

  return <section className="career-library form-card" aria-labelledby="career-library-title">
    <div className="lib-head">
      <div>
        <h2 id="career-library-title">Career Library <HelpLink article="career-library" /></h2>
        <p className="muted">Your profile split into reusable pieces. Expand a job or project to see each contribution, then organise them into
          Career Tracks and tags so the right parts can be chosen for each job. Tracks and tags only point at your records; they never copy or change them. <HelpLink article="career-tracks-tags">Tracks and tags</HelpLink></p>
      </div>
      <button type="button" className="btn btn-ghost btn-sm" onClick={() => run('Refreshing', async () => undefined)}
        title="Show changes made in the career records below">Refresh</button>
    </div>
    {busy && <Busy label={busy} />}
    {error && <Notice kind="error">{error}</Notice>}

    <div className="lib-tracks" role="group" aria-label="Career tracks">
      <button type="button" className={`lib-track ${trackFilter === '' ? 'active' : ''}`} onClick={() => setTrackFilter('')}>All</button>
      {activeTracks.map((t) => <button key={t.id} type="button" className={`lib-track ${trackFilter === t.id ? 'active' : ''}`}
        onClick={() => setTrackFilter(trackFilter === t.id ? '' : t.id)} aria-pressed={trackFilter === t.id}>{t.is_default ? '★ ' : ''}{t.name}</button>)}
      <details className="lib-manage">
        <summary>Manage tracks</summary>
        <div className="lib-row">
          <input aria-label="New track name" placeholder="New track, e.g. Platform Engineering" value={newTrack} maxLength={80} onChange={(e) => setNewTrack(e.target.value)} />
          <button type="button" className="btn btn-secondary btn-sm" disabled={!newTrack.trim()}
            onClick={() => run('Creating track', async () => { await createTrack({ name: newTrack.trim() }); setNewTrack('') })}>Create</button>
        </div>
        {missingSuggestions.length > 0 && <div className="lib-row"><span className="muted small">Suggestions:</span>
          {missingSuggestions.map((s) => <button key={s} type="button" className="lib-chip" onClick={() => run('Creating track', () => createTrack({ name: s }))}>+ {s}</button>)}</div>}
        <ul className="lib-track-list">{lib.tracks.map((t) => <li key={t.id}>
          <span>{t.name}{t.archived_at ? ' (archived)' : ''}{t.is_default ? ' — default' : ''}</span>
          <span className="lib-row">
            {!t.archived_at && !t.is_default && <button type="button" className="btn-link" onClick={() => run('Updating track', () => updateTrack(t.id, { is_default: true }))}>Make default</button>}
            <button type="button" className="btn-link" onClick={() => { const name = window.prompt('Track name', t.name); if (name?.trim()) run('Renaming track', () => updateTrack(t.id, { name: name.trim() })) }}>Rename</button>
            <button type="button" className="btn-link" onClick={() => run('Updating track', () => updateTrack(t.id, { archived: !t.archived_at }))}>{t.archived_at ? 'Restore' : 'Archive'}</button>
            <button type="button" className="btn-link" onClick={() => window.confirm(`Delete the track "${t.name}"? Your career records stay; only this grouping is removed.`) && run('Deleting track', () => deleteTrack(t.id))}>Delete</button>
          </span>
        </li>)}</ul>
      </details>
    </div>

    <div className="lib-filters">
      <input type="search" aria-label="Search the library" placeholder="Search records and contributions…" value={search} onChange={(e) => setSearch(e.target.value)} />
      <select aria-label="Filter by tag" value={tagFilter} onChange={(e) => setTagFilter(e.target.value)}>
        <option value="">All tags</option>
        {lib.tags.map((t) => <option key={t.id} value={t.id}>{TAG_CATEGORY_LABEL[t.category]}: {t.name}</option>)}
      </select>
      <label className="small"><input type="checkbox" checked={showArchived} onChange={(e) => setShowArchived(e.target.checked)} /> Show archived contributions</label>
    </div>

    {lib.assets.length === 0 && <EmptyState title="Your library is empty">Add employment, projects and skills in your profile below, or import your resume above.</EmptyState>}

    {view.map((s) => s.items.length === 0 ? null : <div key={s.type} className="lib-section">
      <h3>{s.title} <span className="muted">({s.items.length})</span></h3>
      {s.items.map(({ asset: a, contributions }) => {
        const parent = a.asset_type === 'experience' || a.asset_type === 'project'
        const key = `${a.asset_type}:${a.id}`
        const expanded = open[key] ?? filtering
        return <article key={a.id} className="lib-asset">
          <header className="lib-row">
            {parent && <button type="button" className="lib-expand" aria-expanded={expanded} aria-label={`${expanded ? 'Collapse' : 'Expand'} ${a.title}`}
              onClick={() => setOpen((o) => ({ ...o, [key]: !expanded }))}>{expanded ? '▾' : '▸'}</button>}
            <strong>{a.title}</strong>{a.subtitle && <span className="muted"> · {a.subtitle}</span>}
            {(a.start_date || a.is_current) && <span className="muted small"> {year(a.start_date)} – {a.is_current ? 'present' : year(a.end_date)}</span>}
            {parent && <Badge>{contributions.length} contribution{contributions.length === 1 ? '' : 's'}</Badge>}
            <AssetChips lib={lib} type={a.asset_type} id={a.id} />
            <button type="button" className="btn-link" onClick={() => setTools(tools === key ? null : key)}>{tools === key ? 'Done' : 'Organise'}</button>
          </header>
          {tools === key && <AssetTools lib={lib} type={a.asset_type} id={a.id} run={run} />}
          {parent && expanded && <div className="lib-contributions">
            {contributions.map((c) => {
              const ckey = `contribution:${c.id}`
              const approved = lib.variants.filter((v) => v.contribution_id === c.id && v.status === 'approved').length
              const drafts = lib.variants.filter((v) => v.contribution_id === c.id && v.status === 'draft').length
              return <div key={c.id} className={`lib-contribution ${c.archived_at ? 'is-archived' : ''}`}>
                <div className="lib-row">
                  <select aria-label="Kind" value={c.kind} onChange={(e) => run('Updating', () => updateContribution(c.id, { kind: e.target.value as Contribution['kind'] }))}>
                    <option value="contribution">Contribution</option><option value="responsibility">Responsibility</option><option value="achievement">Achievement</option>
                  </select>
                  {editing?.id === c.id
                    ? <><textarea rows={2} aria-label="Contribution text" value={editing.text} onChange={(e) => setEditing({ id: c.id, text: e.target.value })} />
                      <button type="button" className="btn btn-secondary btn-sm" onClick={() => run('Saving', async () => { await updateContribution(c.id, { text: editing.text }); setEditing(null) })}>Save</button>
                      <button type="button" className="btn btn-ghost btn-sm" onClick={() => setEditing(null)}>Cancel</button></>
                    : <span className="lib-text">{c.text}</span>}
                </div>
                <div className="lib-row small">
                  <Badge title={c.source_import_id ? 'Linked to the imported resume' : undefined}>{SOURCE[c.source]}</Badge>
                  {c.archived_at && <Badge>Archived</Badge>}
                  {approved > 0 && <Badge tone="ok">{approved} approved wording{approved === 1 ? '' : 's'}</Badge>}
                  {drafts > 0 && <Badge tone="warn">{drafts} draft{drafts === 1 ? '' : 's'} to review</Badge>}
                  <AssetChips lib={lib} type="contribution" id={c.id} />
                  <button type="button" className="btn-link" onClick={() => setEditing({ id: c.id, text: c.text })}>Edit</button>
                  <button type="button" className="btn-link" onClick={() => setTools(tools === ckey ? null : ckey)}>{tools === ckey ? 'Done' : 'Organise & wordings'}</button>
                  <button type="button" className="btn-link" onClick={() => run(c.archived_at ? 'Restoring' : 'Archiving', () => updateContribution(c.id, { archived: !c.archived_at }))}>{c.archived_at ? 'Restore' : 'Archive'}</button>
                  <button type="button" className="btn-link" onClick={() => window.confirm('Delete this contribution with its tags, track links and wordings?') && run('Deleting', () => deleteContribution(c.id))}>Delete</button>
                </div>
                {tools === ckey && <><AssetTools lib={lib} type="contribution" id={c.id} run={run} /><VariantsPanel lib={lib} contribution={c} run={run} /></>}
              </div>
            })}
            <div className="lib-row">
              <input aria-label={`New contribution for ${a.title}`} placeholder="Add a contribution you made here (a fact, in your own words)"
                value={newText[a.id] ?? ''} maxLength={2000} onChange={(e) => setNewText((t) => ({ ...t, [a.id]: e.target.value }))} />
              <button type="button" className="btn btn-secondary btn-sm" disabled={!(newText[a.id] ?? '').trim()}
                onClick={() => run('Adding contribution', async () => {
                  const text = (newText[a.id] ?? '').trim()
                  await createContribution(a.asset_type === 'experience' ? { experience_id: a.id, text } : { project_id: a.id, text })
                  setNewText((t) => ({ ...t, [a.id]: '' }))
                })}>Add</button>
            </div>
          </div>}
        </article>
      })}
    </div>)}

    {lib.tags.length > 0 && <details className="lib-manage">
      <summary>Manage tags ({lib.tags.length})</summary>
      <ul className="lib-track-list">{lib.tags.map((t) => <li key={t.id}>
        <span><Badge>{TAG_CATEGORY_LABEL[t.category]}</Badge> {t.name} <span className="muted small">used {t.usage}×</span></span>
        <span className="lib-row">
          <button type="button" className="btn-link" onClick={() => { const name = window.prompt('Tag name', t.name); if (name?.trim()) run('Renaming tag', () => updateTag(t.id, { name: name.trim() })) }}>Rename</button>
          <button type="button" className="btn-link" onClick={() => window.confirm(`Delete the tag "${t.name}" from everything it labels?`) && run('Deleting tag', () => deleteTag(t.id))}>Delete</button>
        </span>
      </li>)}</ul>
    </details>}
  </section>
}
