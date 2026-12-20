# Help Centre (maintainers)

The in-app Help Centre (`#/help`) has two kinds of content:

| Content | Source | Purpose |
|---|---|---|
| **Articles** (20) | `frontend/src/help/articles/*.ts` | Task-oriented, searchable, with availability labels, walkthroughs, troubleshooting, FAQs and related links |
| **Full user guide** | `docs/user-guide/0*.md` (bundled at build) | The complete manual, also readable on GitHub |

Both describe the same behaviour; when a feature changes, update both.

## Structure

```text
frontend/src/help/
  types.ts            Article, Availability, Step, Faq, Trouble, GlossaryEntry, WorkflowNode
  content.ts          CATEGORIES, ARTICLES (reading order), GLOSSARY, articleById
  articles/start.ts   getting started, overview, workflow (+ WORKFLOW diagram data)
  articles/career.ts  profile, library, tracks and tags
  articles/jobs.ts    discovery, Job Fit
  articles/resumes.ts evidence matching, blueprints, selections, Resume Studio, versions
  articles/applications.ts  approval, cover letters, tracking
  articles/system.ts  AI gateway, backend and deployment, privacy, troubleshooting
  search.ts           ranking, snippets, glossary search (pure)
  HelpLink.tsx        contextual link from app screens
  WorkflowDiagram.tsx interactive workflow
  help.test.ts        accuracy and navigation tests (Node test runner)
frontend/src/pages/Help.tsx   layout, routing, article view, glossary, full guide
```

Routes: `#/help`, `#/help/<article-id>`, `#/help/glossary`, `#/help/guide`.
Older links `#/help/<guide-section-slug>` still open the guide section.

## Writing rules

- Describe only what the app does today. Every article has at least one
  `availability` entry: **implemented**, **optional** (works when
  configured or chosen), **planned** (not available) or **external**
  (needs something outside the app).
- Never promise automatic applying or submitting; the app never submits.
- Say "evidence", "approved", "snapshot" the way the app does (see the
  glossary).
- No secrets, internal hostnames or credentials. Setting names are fine.
- Link articles with `[text](help:article-id)`.

## Adding an article

1. Add it to the right file in `articles/` with a unique kebab-case id.
2. Fill `related` with existing ids; add `screens` where the app links to it.
3. Add `<HelpLink article="…">` on the relevant screen.
4. Run `npm test` in `frontend/` (Node ≥ 22.6 for `--experimental-strip-types`).

## Tests (`help.test.ts`)

- the 20 required sections exist; ids unique; every article complete;
- related links, `help:` links, glossary and workflow targets exist;
- every `HelpLink` in `src/` names an existing article;
- article and step screens are real routes;
- search ranks expected articles; empty and nonsense queries return nothing;
- no sentence promises automatic applying/submitting; Interview Studio is
  described as planned; key statements (never submits, Job Fit ≠ Readiness,
  snapshots, laptop Ollama) are present;
- deployment profiles shown in the app match `backend/src/config/deployment.rs`;
- no secret-looking Vite variables, connection strings or key-like text.
