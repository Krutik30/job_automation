# Career Library (Phase 1, stabilised in Phase 2)

The Career Library organises the **one** Master Career Profile into reusable,
independently selectable assets so that later phases can compose a resume
for a specific job description from the right pieces. It adds structure and
references; it does not add a second profile.

## Data model

```text
user_profiles (one per user, unchanged)
 ├─ work_experiences ─┬─ career_contributions (responsibility | achievement | contribution)
 ├─ projects ─────────┘        └─ contribution_variants (alternative wordings: draft → approved)
 ├─ skills, education, certifications (unchanged)
 └─ career_evidence (unchanged) ──▶ career_evidence_links ──▶ any asset

career_tracks (user-owned)  ──▶ career_track_items (asset reference + primary/secondary)
career_tags (user, category, name) ──▶ career_tag_links (asset reference)
```

| Entity | Purpose | Key rules |
|---|---|---|
| `career_contributions` | One selectable piece of work inside an employment or a project | Exactly one parent; `text` is the user's fact; `source` = manual / profile / import / migrated; `source_import_id` traces imported lines; archived rather than deleted when removed from the profile form |
| `career_tracks` | User-managed views such as *Backend Engineering* | Unique name per user (case-insensitive); at most one default; archive keeps memberships; delete removes only memberships |
| `career_track_items` | Asset ∈ track, with `primary`/`secondary` relevance | Reference (`asset_type`, `asset_id`); an asset can be in many tracks |
| `career_tags` / `career_tag_links` | Labels in categories: technical skill, responsibility, domain, capability, work type, relevance, preference, other | Unique per user + category + lower(name); a tag is **not** proof of proficiency |
| `career_evidence_links` | Which existing evidence supports which asset | Evidence rows themselves are unchanged |
| `contribution_variants` | Other wordings of the same contribution for an angle (backend, data, automation …) | Link to the original; `origin` user/ai; `status` draft/approved/rejected; deterministic checks in `review_notes`; numbers not in the original block approval; AI drafts are never approved automatically; editing the original returns approved variants to draft |

Asset types: `experience`, `project`, `skill`, `education`,
`certification`, `contribution`, `evidence` (and `track` for tags).

## Compatibility with existing features

`work_experiences.achievements` remains the field Resume Studio, job fit,
cover letters and the existing APIs read. Two triggers keep it and the
contributions in step:

- writing the array (experience form, resume import, legacy API) adds a
  contribution per new line, **rewords the same contribution** when a line
  is edited in place (Phase 2; its id and associations are kept) and
  **archives** contributions whose line was removed (tags, tracks and
  variants are kept);
- writing contributions (Career Library) rebuilds the array from the
  non-archived contributions in order.

The migration backfills one contribution per existing achievement line
(`source = migrated`) without rewriting any array. Existing resume versions
keep their own profile snapshot; submitted applications are unchanged.
`PUT /experiences/{id}` (and the other career resources) now changes only the
fields sent, so an update without `achievements` no longer clears them.

Project contributions are used by Resume Studio when they are selected for a
job (Phase 2); otherwise projects keep `description`/`outcomes`.

## Resume import

Imported employment uses the existing review/approval flow. On approval the
achievement lines become contributions through the trigger and are marked
`source = import` with `source_import_id`, next to the existing
`resume_import_records` trace. Replacing an existing employment is now
**append-only** for list fields: new lines are added, existing lines (and the
contributions behind them) are never overwritten. Identical lines are never
duplicated.

## Ownership and privacy

- Every new table has `user_id` (cascade with the account) and every API
  query is scoped to the caller.
- References to assets are accepted only after the API confirms the asset
  belongs to the caller (`library::owns`); other users' ids answer 404.
- Polymorphic references cannot use foreign keys, so `AFTER DELETE` triggers
  on each asset table remove its tags, track memberships and evidence links.
  Deleting a track, tag or link never deletes an asset.
- AI drafts of variants go through the AI gateway (purpose `resume`), so the
  user's AI route, consent and budget apply; the prompt contains only that
  user's contribution and its record.

## API (`/api/v1/library`)

`GET /library` returns assets, contributions, tracks, tags, links and
variants in one response. Mutations: contributions (`POST`, `PUT`/`DELETE
/{id}`), tracks (`POST`, `PUT`/`DELETE /{id}`, `PUT`/`DELETE
/{id}/items/{type}/{asset}`), tags (`POST` returns the existing tag for a
duplicate, `PUT`/`DELETE /{id}`, `PUT`/`DELETE /{id}/links/{type}/{asset}`),
evidence links (`PUT`/`DELETE /evidence/{id}/links/{type}/{asset}`) and
variants (`POST /contributions/{id}/variants`, `POST
/contributions/{id}/variants/draft`, `PUT`/`DELETE /variants/{id}`, `POST
/variants/{id}/approve|reject`). Details in
[API_DOCUMENTATION.md](../backend/API_DOCUMENTATION.md).

## JD-specific composition (Phase 2)

Implemented: Resume Blueprints, the JD-to-Career matching engine,
job-specific selections and selection-driven Resume Studio, plus the
integrity fixes listed there. See
[CAREER_INTELLIGENCE.md](CAREER_INTELLIGENCE.md). Project contributions are
now used by Resume Studio when selected, and imported project outcomes
become project contributions.
