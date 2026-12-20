/**
 * Help Centre accuracy, navigation and search tests.
 *
 * Runs with Node's built-in test runner and type stripping (no extra
 * dependency): `npm test` (see package.json). Excluded from the app's
 * TypeScript build (tsconfig.app.json).
 */
import assert from 'node:assert/strict'
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { test } from 'node:test'
import { ARTICLES, CATEGORIES, GLOSSARY, WORKFLOW, articleById } from './content.ts'
import { articleLinks, articleText, searchArticles, searchGlossary } from './search.ts'

const SRC = fileURLToPath(new URL('..', import.meta.url))
const ROOT = join(SRC, '..', '..')

function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) return sourceFiles(path)
    return /\.tsx?$/.test(name) && !name.endsWith('.test.ts') ? [path] : []
  })
}

test('the twenty required Help Centre sections exist', () => {
  const required = [
    'Getting started', 'Application overview', 'Complete job search workflow', 'Master Career Profile',
    'Career Library and contributions', 'Career Tracks and Tags', 'Job Discovery and Search Profiles', 'Job Analysis and Job Fit',
    'Career Intelligence and evidence matching', 'Resume Blueprints', 'Job-specific resume selections', 'Resume Studio and Resume Readiness',
    'Resume versions and exports', 'Application preparation and approval', 'Cover letters', 'Application and interview tracking',
    'AI Gateway and AI providers', 'Backend and deployment configuration', 'Privacy and security', 'Troubleshooting and FAQ',
  ]
  const titles = ARTICLES.map((a) => a.title.toLowerCase())
  for (const title of required) assert.ok(titles.includes(title.toLowerCase()), `missing article: ${title}`)
})

test('article ids are unique and every article is complete', () => {
  const ids = ARTICLES.map((a) => a.id)
  assert.equal(new Set(ids).size, ids.length, 'duplicate article id')
  for (const a of ARTICLES) {
    assert.match(a.id, /^[a-z0-9-]+$/, `id ${a.id}`)
    assert.ok(CATEGORIES.some((c) => c.id === a.category), `${a.id}: unknown category`)
    assert.ok(a.summary.length > 20 && a.body.length > 40, `${a.id}: summary and body`)
    assert.ok(a.availability.length > 0, `${a.id}: must say what is implemented, optional, planned or external`)
    assert.ok(!['glossary', 'guide'].includes(a.id), `${a.id}: reserved route`)
  }
})

test('related articles, in-body links, glossary and workflow point at existing articles', () => {
  for (const a of ARTICLES) {
    for (const r of a.related) assert.ok(articleById(r), `${a.id}: related ${r} does not exist`)
    assert.ok(!a.related.includes(a.id), `${a.id} relates to itself`)
    for (const l of articleLinks(a.body)) assert.ok(articleById(l), `${a.id}: link help:${l} does not exist`)
  }
  for (const g of GLOSSARY) if (g.article) assert.ok(articleById(g.article), `glossary ${g.term}`)
  for (const n of WORKFLOW) assert.ok(articleById(n.article), `workflow ${n.id}`)
})

test('every contextual HelpLink in the app names an existing article', () => {
  let count = 0
  for (const file of sourceFiles(SRC)) {
    const text = readFileSync(file, 'utf8')
    for (const m of text.matchAll(/<HelpLink\s+article="([^"]+)"/g)) {
      count++
      assert.ok(articleById(m[1]), `${file}: HelpLink to unknown article ${m[1]}`)
    }
  }
  assert.ok(count >= 10, `expected contextual links on the main screens, found ${count}`)
})

test('step and article screens are real routes', () => {
  const router = readFileSync(join(SRC, 'lib', 'router.ts'), 'utf8')
  const routes = [...(/const ROUTES: Route\[\] = \[([^\]]+)\]/.exec(router)?.[1] ?? '').matchAll(/'([a-z]+)'/g)].map((m) => m[1])
  assert.ok(routes.includes('help') && routes.includes('system'))
  for (const a of ARTICLES) {
    for (const s of a.screens ?? []) assert.ok(routes.includes(s), `${a.id}: screen ${s}`)
    for (const st of a.steps ?? []) if (st.screen) assert.ok(routes.includes(st.screen), `${a.id}: step screen ${st.screen}`)
  }
})

test('search ranks the right articles', () => {
  const top = (q: string, n = 3) => searchArticles(ARTICLES, q).slice(0, n).map((h) => h.article.id)
  assert.ok(top('readiness').includes('resume-studio'))
  assert.ok(top('job fit readiness', 5).includes('job-fit'))
  assert.ok(top('consent').includes('privacy-security'))
  assert.ok(top('AI_EXECUTION_ENABLED', 5).includes('ai-gateway'))
  assert.ok(top('blueprint').includes('resume-blueprints'))
  assert.ok(top('cloud lightweight').includes('backend-and-deployment'))
  assert.deepEqual(searchArticles(ARTICLES, ''), [])
  assert.deepEqual(searchArticles(ARTICLES, 'zzqxv-not-a-word'), [])
  assert.ok(searchGlossary(GLOSSARY, 'evidence gap').some((g) => g.term === 'Evidence gap'))
  const hit = searchArticles(ARTICLES, 'compute node')[0]
  assert.ok(hit.snippet.length > 0 && hit.snippet.length < 200)
})

test('articles do not promise behaviour the app does not have', () => {
  const all = ARTICLES.map((a) => ({ id: a.id, text: articleText(a) }))
  for (const { id, text } of all) {
    for (const sentence of text.split(/(?<=[.!?])\s+|\n/)) {
      if (/automatically (apply|applies|submit|submits)|submits? (the )?applications? for you|applies for you/i.test(sentence)) {
        assert.match(sentence, /\b(never|not|no)\b/i, `${id}: "${sentence.trim()}"`)
      }
      if (/Interview Studio/.test(sentence) && !/planned|not available|until/i.test(sentence) && !/\|/.test(sentence)) {
        assert.fail(`${id}: Interview Studio must be described as planned: "${sentence.trim()}"`)
      }
    }
  }
  const text = (id: string) => articleText(articleById(id)!)
  assert.match(text('application-approval'), /never submits/i)
  assert.match(text('job-discovery'), /Discovering a job never applies/i)
  assert.match(text('job-fit'), /Job Fit is not Resume Readiness/)
  assert.match(text('resume-selections'), /Snapshots/)
  assert.match(text('ai-gateway'), /cannot reach `localhost`/)
  assert.match(text('backend-and-deployment'), /independent/)
  // Resume Store and India / Global discovery.
  assert.match(text('resume-library'), /never quietly re-created/)
  assert.match(text('india-global-discovery'), /never assumed to be India/)
  assert.match(text('india-global-discovery'), /Naukri/)
  assert.match(text('deduplication'), /Suggested only/)
  assert.match(text('discovery-intelligence'), /not recorded/)
})

test('deployment profiles in the app match the backend', () => {
  const backend = readFileSync(join(ROOT, 'backend', 'src', 'config', 'deployment.rs'), 'utf8')
  const ids = [...(/PROFILE_IDS: &\[&str\] = &\[([^\]]+)\]/.exec(backend)?.[1] ?? '').matchAll(/"([a-z_]+)"/g)].map((m) => m[1])
  assert.equal(ids.length, 4)
  const page = readFileSync(join(SRC, 'pages', 'SystemConfiguration.tsx'), 'utf8')
  const shown = [...page.matchAll(/\{ id: '([a-z_]+)', label:/g)].map((m) => m[1])
  assert.deepEqual([...shown].sort(), [...ids].sort())
  const help = articleText(articleById('backend-and-deployment')!)
  for (const label of ['Local Development', 'Cloud Lightweight', 'Cloud with External AI', 'Portable Compute']) assert.ok(help.includes(label), label)
})

test('configuration secrecy: no secrets in frontend configuration or help', () => {
  const example = readFileSync(join(ROOT, 'frontend', '.env.example'), 'utf8')
  const vars = [...example.matchAll(/^#?\s*(VITE_[A-Z_]+)=/gm)].map((m) => m[1])
  for (const v of vars) assert.ok(!/KEY|SECRET|TOKEN|PASSWORD|DATABASE/.test(v), `${v} looks like a secret in a public Vite variable`)
  for (const file of sourceFiles(SRC)) {
    const text = readFileSync(file, 'utf8')
    assert.ok(!/import\.meta\.env\.(?!VITE_(BACKENDS|DEFAULT_BACKEND|API_BASE_URL)\b)VITE_/.test(text), `${file}: unexpected Vite variable`)
    assert.ok(!/postgres(ql)?:\/\/[^<\s]*@/.test(text), `${file}: connection string`)
  }
  for (const a of ARTICLES) assert.ok(!/(sk-[A-Za-z0-9]{10,}|AIza[0-9A-Za-z_-]{10,})/.test(articleText(a)), `${a.id}: key-like text`)
})
