import type { Article } from '../types.ts'

export const JOBS: Article[] = [
  {
    id: 'job-discovery',
    title: 'Job Discovery and Search Profiles',
    category: 'jobs',
    summary: 'Search profiles describe what you want; discovery collects matching jobs twice a day and when you ask, from sources that permit automated access.',
    keywords: ['search profile', 'discover now', 'schedule', 'sources', 'linkedin', 'naukri', 'indeed', 'ats', 'greenhouse', 'lever', 'web search', 'exclusions', 'duplicate'],
    availability: [
      { kind: 'implemented', text: 'Search profiles, twice-daily discovery, manual runs, deduplication and freshness.' },
      { kind: 'external', text: 'Web search and some job APIs need provider keys configured by the administrator.' },
    ],
    body: `A **search profile** is a named search such as *Backend Engineer – India*: titles, skills (with level), locations and work mode, experience, optional salary, exclusions and an optional extra schedule. You can have several; all results land in the same Discover list.

**Discovery** runs automatically twice a day (08:00 and 20:00 India time by default) for every enabled profile, and whenever you click **Discover now** in the Discover status bar. You can keep working while it runs.

- Each job is kept once even when several sites list it; the job shows every source.
- Reposts and expired postings are detected.
- After discovery each job is analysed and gets a [Job Fit Score](help:job-fit).

**Discovering a job never applies to it.** Nothing is sent to an employer until *you* submit on their site.

**Coverage.** Only sources that allow automated access are used: public job APIs, company applicant-tracking boards (Greenhouse, Lever, Ashby, Recruitee, Workable, SmartRecruiters), web search when configured, and career pages that permit crawling. The app never logs in to sites, bypasses paywalls or CAPTCHAs, or scrapes sites that forbid it, so some jobs you see elsewhere will be missing.`,
    steps: [
      { title: 'Open Discover → Manage', detail: 'Or Create a search profile when you have none.', screen: 'discover' },
      { title: 'Fill in the profile', detail: 'Titles (suggestions from your history), skills and their level, locations, experience, exclusions.', screen: 'discover' },
      { title: 'Create profile and run', detail: 'Click Create profile, then Discover now. Use Show jobs to see only this profile\'s results.', screen: 'discover' },
    ],
    troubleshooting: [
      { symptom: 'Discover is empty', cause: 'No search profile, or exclusions/locations filter everything out.', solution: 'Create a profile, loosen exclusions and locations, then click Discover now.' },
      { symptom: 'A job I saw on another site is missing', cause: 'That site does not permit automated access.', solution: 'Ask the administrator to add the company\'s careers board if it has a supported one.' },
    ],
    related: ['job-fit', 'complete-workflow', 'tracking'],
    screens: ['discover'],
  },
  {
    id: 'job-fit',
    title: 'Job Analysis and Job Fit',
    category: 'jobs',
    summary: 'Each job is analysed and scored 0–100 against your profile. Job Fit is about your evidence for the role, not about the resume.',
    keywords: ['score', 'fit score', 'strong fit', 'stretch', 'jd analysis', 'insufficient profile data', 'ranking', 'analysis pending', 'readiness difference'],
    availability: [
      { kind: 'implemented', text: 'Rules-based analysis and scoring for every job.' },
      { kind: 'optional', text: 'AI-assisted job-description analysis when AI is available; otherwise rules only.' },
    ],
    body: `Each job's description is analysed into required and preferred skills, experience and responsibilities (**JD analysis**). The **Job Fit Score** compares that with your profile:

| Score | Label |
|---|---|
| 75–100 | Strong fit |
| 55–74 | Good fit |
| 35–54 | Stretch |
| 0–34 | Weak fit |

It combines skills (demonstrated counts more than listed), title and seniority, experience, domain and location. The **Fit** tab in the job workspace shows what helped and what is missing. *Insufficient profile data* means your profile is too thin to judge.

### Job Fit is not Resume Readiness

| | Job Fit | Resume Readiness |
|---|---|---|
| Question | How well does your **evidence** match this role? | How well does **this resume** communicate the evidence you selected? |
| Computed | When the job is analysed | After a resume version is generated |
| Lowered by | Evidence gaps (requirements nothing in your records shows) | Unshown supported requirements, unverified statements, few results, wrong length |

Evidence gaps lower Job Fit, not Readiness: a resume cannot fix a missing skill, and the app never claims one. See [Resume Studio and Resume Readiness](help:resume-studio).`,
    troubleshooting: [
      { symptom: 'Jobs stay "Analysis pending" for a long time', cause: 'AI is busy, paused, offline or switched off on this server.', solution: 'Jobs still get a rules score. An administrator can check System configuration → Diagnostics.' },
    ],
    faqs: [
      { q: 'Should I skip Stretch jobs?', a: 'Not necessarily. The score is a guide; a Stretch can be worth applying to.' },
    ],
    related: ['career-intelligence', 'resume-studio', 'job-discovery'],
    screens: ['discover', 'saved'],
  },
  {
    id: 'india-global-discovery',
    title: 'India and Global discovery',
    category: 'jobs',
    summary: 'Each search profile looks in India, Globally or both; every job is labelled with a region, and a remote job is never assumed to be open to India.',
    keywords: ['india', 'global', 'scope', 'region', 'remote india', 'hybrid', 'eligibility', 'naukri', 'foundit', 'timesjobs', 'iimjobs', 'hirist', 'instahyre', 'cutshort', 'country'],
    availability: [
      { kind: 'implemented', text: 'Scopes per profile, per-scope source choices, region labels and filters.' },
      { kind: 'external', text: 'Adzuna, Jooble, SearXNG and Brave need server-side configuration by the administrator.' },
      { kind: 'external', text: 'Indian job portals (Naukri, Foundit, TimesJobs, IIMJobs, Hirist, Instahyre, Cutshort) are not collected from: no public job-seeker API or permitted feed; some offer partner programmes for employers only. Save their jobs by URL or by hand.' },
    ],
    body: `**Scope** (in each search profile): *India* (default), *Global* or *All jobs*.

| Scope | Sources | Web-search phrasing |
|---|---|---|
| India | Indian employer career pages and ATS boards, Adzuna India, Jooble, web search | Your Indian locations, "India", "remote India" |
| Global | Remotive, Jobicy, Remote OK, employer boards, web search | Your non-Indian locations, "remote" |
| All jobs | Everything | Both |

In **Discover → Manage → Sources for India and Global** you can switch sources on or off for each scope separately.

**Regions.** Every job is labelled: *India*, *Hybrid (India)*, *Remote (India)*, *Global remote*, *Other country* or *Location unknown*. Rules:

- a remote job counts as India only when the posting says India (or an Indian city);
- *Remote — US only* or *Remote — Europe only* is **Other country**, not global;
- a job without a location is **Location unknown** — never assumed to be India. It is kept and shown under *All jobs*.

A run in the India scope skips postings clearly elsewhere (counted as *outside scope*), and vice versa. Your hard exclusions, freshness rules and the show-all policy apply as before.`,
    faqs: [
      { q: 'Why are Naukri or Instahyre jobs missing?', a: 'Those portals have no public API for job seekers and restrict automated access, so the app does not collect from them. Many of their employers publish the same roles on their own career pages or ATS boards, which the India scope uses.' },
      { q: 'My older profiles changed scope?', a: 'Profiles whose locations were all Indian became India; all others became All jobs, which behaves exactly as before.' },
    ],
    related: ['job-discovery', 'deduplication', 'discovery-intelligence'],
    screens: ['discover'],
  },
  {
    id: 'deduplication',
    title: 'Duplicate detection',
    category: 'jobs',
    summary: 'Exact copies are linked automatically; look-alikes are only suggested, because one company can have several genuine openings with the same title.',
    keywords: ['duplicate', 'possible duplicate', 'same job', 'merge', 'provenance', 'sources', 'repost', 'expired'],
    availability: [{ kind: 'implemented', text: 'Automatic linking of exact copies; review of possible duplicates; full source history.' }],
    body: `| Level | Rule | Result |
|---|---|---|
| 1 Exact | Same source id, or same normalised URL | One job; the extra source is linked |
| 2 Strong identity | Same company and title, compatible location | Needed for levels 3 and 4 |
| 3 Content | Level 2 + long, near-identical descriptions (≥ 85 %) | Linked automatically (a repost when it is the same site under a new id) |
| 4 Probable | Level 2 + similar (≥ 50 %) or too-short descriptions | **Suggested only** |

**Possible duplicates** (Discover → *Possible duplicates to review*): choose *Same job* (keep one; the other is hidden but kept with its sources and history — you can undo) or *Different vacancies*.

Every job keeps every source that listed it, with first and last seen dates, the extraction method and parser version. Jobs that disappear from their source are marked *possibly expired* / *expired*, never deleted. Title synonyms (SDE = Software Engineer) are used for ranking only, never to merge jobs.`,
    related: ['india-global-discovery', 'job-discovery', 'job-fit'],
    screens: ['discover'],
  },
  {
    id: 'discovery-intelligence',
    title: 'Discovery Intelligence',
    category: 'jobs',
    summary: 'What discovery actually produced — per run, source and region — measured from stored run records.',
    keywords: ['metrics', 'dashboard', 'source health', 'duplicate rate', 'extraction', 'brave', 'searxng', 'budget', 'usage', 'not recorded'],
    availability: [
      { kind: 'implemented', text: 'Run, source and region metrics for your runs; provider usage and registry health for administrators.' },
      { kind: 'external', text: 'Brave costs depend on your Brave plan; enter its price to see an estimate next to recorded usage.' },
    ],
    body: `**Operations → Discovery intelligence** shows, for a date range, scope and source:

- **Totals**: listings found, new unique jobs, previously known, updated, linked duplicates, possible duplicates, inferred expiries and extraction failures;
- **Regions**: your jobs per region now, how many fit well, applications, and what runs saved per region;
- **Why postings were not saved**: filter reasons, invalid records, out of scope, per-source limits;
- **Sources**: health, last success and failure (with the error), found, new, duplicate rate, extraction success, average time, missing descriptions, regions;
- **Run history** with failures, and *Retry failed sources*.

Administrators also see **metered providers** (Brave, SearXNG: requests today and this month, caps, budget exhausted) and the shared employer registry.

> Every figure comes from stored records. Runs from before a measure existed show **not recorded** — nothing is estimated or back-filled.`,
    related: ['india-global-discovery', 'deduplication', 'ai-gateway'],
    screens: ['operations'],
  },
]
