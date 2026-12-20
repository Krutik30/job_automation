import type { Article } from '../types.ts'

export const SYSTEM: Article[] = [
  {
    id: 'ai-gateway',
    title: 'AI Gateway and AI providers',
    category: 'system',
    summary: 'Where AI may run — private Ollama, compute nodes or online providers — how each task is routed, and what happens when AI is unavailable.',
    keywords: ['ollama', 'gemini', 'openai', 'anthropic', 'claude', 'provider', 'route', 'strict', 'fallback', 'compute node', 'worker', 'budget', 'kill switch', 'ai disabled', 'laptop'],
    availability: [
      { kind: 'implemented', text: 'Every feature has a rules-only path; AI is never required.' },
      { kind: 'optional', text: 'Private Ollama on the server, compute nodes, and online providers — each only when configured.' },
      { kind: 'external', text: 'Online providers need an account and API key with that company; compute nodes need a computer running Ollama and the worker program.' },
    ],
    body: `All AI calls go through one **AI gateway**. For each task (job analysis, resume writing, resume import, wording drafts) the administrator chooses a **route**:

- **Private AI (Ollama)** — on the server (*direct*) or on a **compute node**: a computer running Ollama and the worker program that connects *outbound* to the backend, collects queued AI tasks and returns results. Your data stays inside your Job Search OS.
- **Online providers** — Google Gemini, OpenAI or Anthropic Claude — used only when the administrator enabled them **and** you allowed that provider in Account.

**Strict routes never fall back silently.** A task set to one provider uses only that provider; if it is unavailable the app uses its rules-only result instead of sending your data elsewhere.

**When AI is unavailable** (no model, node offline, budget reached, consent off, or AI switched off on the server):

| Feature | Without AI |
|---|---|
| Job analysis and Job Fit | Rules-based analysis and score |
| Resume import | Basic extraction |
| Career selection | Rules-based requirement extraction |
| Resume generation | Built from your own wording; still validated |
| Wording drafts | Write the wording yourself |
| Cover letters | Unchanged (always rules) |

**AI switched off on the server.** A server can run with \`AI_EXECUTION_ENABLED=false\` (the *Cloud Lightweight* profile does this by default). Then no Ollama, compute-node or online call is made by that server; AI-only buttons explain that AI is unavailable. System configuration shows the state.

**Your laptop's Ollama and a cloud backend.** A cloud backend cannot reach \`localhost\` on your laptop, and Ollama must never be exposed to the internet. The supported way is to run your laptop as a **compute node** (administrators set this up). That needs AI execution enabled on the server with workers mode; with Cloud Lightweight it is off.

**Validation is the same for every model**: which provider answered never changes how claims are checked.`,
    faqs: [
      { q: 'Does my phone need a local model?', a: 'No. A phone only talks to the backend. AI, if any, runs on the server, a compute node or an online provider.' },
      { q: 'Can switching backend turn AI on or off?', a: 'Switching backend changes which server you use; each server has its own AI configuration. Your browser never changes a server\'s AI settings.' },
    ],
    related: ['privacy-security', 'backend-and-deployment', 'troubleshooting'],
    screens: ['system', 'operations'],
  },
  {
    id: 'backend-and-deployment',
    title: 'Backend and deployment configuration',
    category: 'system',
    summary: 'Which backend your browser uses, the four deployment modes, the deployment profiles, and which settings live where.',
    keywords: ['backend', 'switch backend', 'local', 'cloud', 'oracle', 'oci', 'phone', 'deployment profile', 'cloud lightweight', 'portable compute', 'diagnostics', 'vite_backends', 'cors', '2 gb'],
    availability: [
      { kind: 'implemented', text: 'Backend switching, connection tests, deployment profiles, administrator diagnostics.' },
      { kind: 'external', text: 'Servers, domains, HTTPS and environment files are set up by whoever runs the deployment.' },
    ],
    body: `**Backend selection and AI execution are independent.** Your browser chooses a backend; each backend decides for itself where AI may run.

**System configuration** (menu → System) shows:

1. **Backend connection** — the backend this browser uses, its database, reachability from this device, and backends you can switch to. Switching reloads the app; each backend has its own database and accounts, and nothing is copied or merged.
2. **AI execution** — whether this backend may run AI and where.
3. **Deployment profile** — how this backend is deployed.
4. **Diagnostics** (administrators) — live checks of the database, AI, scheduler, storage and memory. Values marked *measured* were read from the server just now; others are configuration.
5. **Where settings live.**

### The four ways to run it

| Mode | Frontend | Backend and database | AI |
|---|---|---|---|
| Local development | Your computer | Your computer, local PostgreSQL | Local Ollama, optional |
| Laptop with cloud backend | Your laptop | Cloud API and its PostgreSQL | Whatever the cloud backend allows; your laptop's Ollama only as a compute node |
| Phone | Browser or installed app | Cloud API | Off unless the server has a provider configured; no local model needed |
| Cloud lightweight server | — | API, PostgreSQL, discovery, schedules on ~2 GB RAM | None (AI execution disabled) |

### Deployment profiles

| Profile | AI on the server |
|---|---|
| Local Development | As configured |
| Cloud Lightweight | Off: no Ollama, models or AI calls |
| Cloud with External AI | Online providers only, with consent and budgets |
| Portable Compute | Compute nodes only |

The profile is set by the server administrator and only supplies defaults. It cannot be changed from the browser.`,
    troubleshooting: [
      { symptom: 'A backend shows "Not reachable from this device"', cause: 'It is a local backend on another computer, or it is stopped.', solution: 'A local backend works only on the computer that runs it. Use the cloud backend from a phone.' },
      { symptom: 'Switching backend asks me to sign in again', cause: 'Each backend has its own accounts and sessions.', solution: 'Sign in with your account on that backend.' },
      { symptom: 'A backend added in the browser cannot be used', cause: 'The backend does not allow this site in CORS_ALLOWED_ORIGINS, or it uses http:// on a remote host.', solution: 'Ask the administrator to allow this site; use https:// for remote backends.' },
    ],
    related: ['ai-gateway', 'privacy-security', 'application-overview'],
    screens: ['system', 'operations'],
  },
  {
    id: 'privacy-security',
    title: 'Privacy and security',
    category: 'system',
    summary: 'Your workspace is private, online AI needs your consent per provider, and no secret ever reaches the browser.',
    keywords: ['privacy', 'consent', 'external ai', 'security', 'password', 'session', 'cookie', 'administrator', 'data', 'budget', 'limit'],
    availability: [{ kind: 'implemented', text: 'Per-user isolation, consent controls, budgets, secure sessions.' }],
    body: `- **Private workspace.** Other users — administrators included — cannot open your profile, jobs, resumes or applications. Administrators manage accounts and system settings only.
- **Online AI consent.** Account → AI and privacy → *Allow my career data to be sent to the online AI providers I select* is **off by default**. While off, none of your data goes to an online provider. Turning it off removes all provider choices immediately.
- **What is sent** when you allow a provider: only the text needed for that one task. Email addresses and phone numbers are removed first. Other users' data, passwords and sign-in information are never sent.
- **Budgets.** Online AI stops for the month when you reach your limit or the whole system reaches its budget; private AI and rules keep working.
- **Sign-in.** A secure, HttpOnly cookie; your password is never stored in the browser. Sessions expire after inactivity and when your password changes.
- **Secrets stay on the server.** Provider keys are encrypted on the server and never shown after saving; database and server credentials are never returned to any page.`,
    related: ['ai-gateway', 'backend-and-deployment'],
    screens: ['account'],
  },
  {
    id: 'troubleshooting',
    title: 'Troubleshooting and FAQ',
    category: 'support',
    summary: 'Symptoms, causes and fixes for the most common problems, and answers to frequent questions.',
    keywords: ['problem', 'error', 'not working', 'faq', 'help', '429', 'session expired', 'empty', 'slow'],
    availability: [{ kind: 'implemented', text: 'Applies to the current version.' }],
    body: 'Each row below is a symptom you might see, what usually causes it, and what to do. Expand a question for its answer.',
    troubleshooting: [
      { symptom: 'Sent back to the sign-in screen', cause: 'The session expired after inactivity or your password changed.', solution: 'Sign in again.' },
      { symptom: 'Discover is empty', cause: 'No search profile yet, or exclusions and locations filter everything out.', solution: 'Create a search profile and click Discover now; check exclusions.' },
      { symptom: 'Jobs show "Analysis pending" for a long time', cause: 'AI is busy, paused, offline or switched off on this server.', solution: 'Jobs still get a rules score. Administrators: System configuration → Diagnostics.' },
      { symptom: '"AI is switched off on this server"', cause: 'The server runs with AI_EXECUTION_ENABLED=false (for example the Cloud Lightweight profile).', solution: 'Use the manual or basic option the screen offers. Everything else works.' },
      { symptom: 'Job Fit says "Insufficient profile data"', cause: 'The profile has too little experience or skills.', solution: 'Add experience records and the skills you used in them.' },
      { symptom: 'Resume cannot be approved', cause: 'Claims need confirmation or are unsupported.', solution: 'Answer the questions or remove the claims.' },
      { symptom: 'Online AI is never used', cause: 'Consent is off, the provider is not allowed, a limit is reached, the administrator has not enabled it, or AI is off on the server.', solution: 'Check Account → AI and privacy, then ask the administrator.' },
      { symptom: '"Request failed (429)"', cause: 'Too many requests in a short time.', solution: 'Wait a minute and try again.' },
      { symptom: 'The app says you are offline', cause: 'No connection to the backend.', solution: 'Reconnect. Data is not shown offline, so you never see stale information.' },
    ],
    faqs: [
      { q: 'Does the app apply to jobs for me?', a: 'No. It prepares everything, opens the employer\'s page and records what you tell it. You submit applications yourself. Discovering a job never applies to it.' },
      { q: 'Can the app invent experience?', a: 'No. Every resume claim must be supported by your records; unsupported claims are excluded and block approval. AI never approves wordings or resumes.' },
      { q: 'Who can see my data?', a: 'Only you. Administrators cannot open your career data, jobs, resumes or applications.' },
      { q: 'Is my data sent to AI companies?', a: 'Only if you allow a specific provider in Account → AI and privacy and the administrator enabled it.' },
      { q: 'What happens if a computer running AI is switched off?', a: 'Nothing is lost. Its unfinished tasks go back to the queue; another node or the rules handle them.' },
      { q: 'Why did my old resume not change after I edited my profile?', a: 'Versions are snapshots. They show "profile changed"; generate a new version to use the changes.' },
    ],
    related: ['getting-started', 'ai-gateway', 'backend-and-deployment'],
    screens: ['help'],
  },
  {
    id: 'intelligence-modes',
    title: 'Rules, hybrid and AI-enhanced processing',
    category: 'system',
    summary: 'Rust rules do the matching, scoring and validation; AI is optional and, by default, only asked about what the rules could not resolve.',
    keywords: ['rules only', 'hybrid', 'ai enhanced', 'deterministic', 'intelligence mode', 'uncertainty', 'why was ai used', 'token'],
    availability: [
      { kind: 'implemented', text: 'All three modes; every AI feature has a rules-based result.' },
      { kind: 'optional', text: 'AI interpretation and wording, when a provider or local model is configured and permitted.' },
    ],
    body: `Administrators choose the **intelligence mode** (System configuration shows it):

| Mode | What happens |
|---|---|
| Rules only | Rust only. No AI model is called, probed or queued. |
| Hybrid (default) | Rust first. AI is asked only about parts of a job description the rules could not resolve — requirements, structure, experience, seniority or contradictions — or when you click an explicit AI action. |
| AI enhanced | Rules plus AI interpretation whenever AI is available and permitted. |

A server with AI switched off (\`AI_EXECUTION_ENABLED=false\`) is always rules only, whatever the mode says.

**Never a reason for AI:** a low Job Fit Score. The rules decide relevance; AI only helps interpret unclear text.

**What works without AI:** discovery, regions, duplicates, Job Fit with evidence, career selection, resume generation from your own approved wording, claim validation, cover-letter drafts, exports, tracking.

**When AI is used**, the analysis says why ("AI was used to resolve: experience, seniority"). Consent, provider routes and monthly budgets still apply, and only the text needed for that one task is sent.

**Evidence classes** in Job Fit: *strong* (used in a saved experience or project), *partial* (listed only), *transferable* (related skill — never counted), *learning* (never counted), *missing* (never claimed), *unverified* (not assessed). Evidence coverage and the posting's unresolved points are shown separately from the score.`,
    related: ['ai-gateway', 'semantic-search', 'job-fit'],
    screens: ['system'],
  },
  {
    id: 'semantic-search',
    title: 'Semantic search and embeddings',
    category: 'system',
    summary: 'Optional search by meaning across your jobs, contributions and projects, with a word-search fallback. Embeddings find related records; they never prove anything.',
    keywords: ['semantic', 'embedding', 'vector', 'pgvector', 'search by meaning', 'related evidence', 'indexing', 'ollama embedding'],
    availability: [
      { kind: 'optional', text: 'Needs an embedding model on a server where embeddings are enabled; otherwise word search is used.' },
      { kind: 'external', text: 'The embedding model is installed by whoever runs the server (never downloaded by the app).' },
      { kind: 'planned', text: 'Online embedding providers are not implemented; private data is only embedded by the configured local model.' },
    ],
    body: `**Embeddings** turn text into numbers so that records with similar meaning can be found — for example a contribution about "a high-throughput event-processing platform" for a job asking for "distributed systems".

Where it is used:

- **Search by meaning** boxes in Discover (jobs) and Career profile (contributions, projects). Each result says whether it came from meaning or from words.
- **Career selection**: under a requirement without strong evidence, *Possibly related* shows close contributions. They are hints — include one only if it really shows the requirement. Support levels, exclusions, approved wording and your choices never change.
- **Possible duplicates**: very similar descriptions from the *same employer* are suggested for review; nothing is merged.

Embeddings run separately from conversational AI: a local machine can embed while AI chat is off. A small cloud server usually has embeddings disabled and uses word search. Your vectors are private to you, are rebuilt from your records when they change, and are deleted when the record is deleted.

System configuration → *Intelligence and vectors* shows whether semantic retrieval is in use, waiting for indexing, missing a model or disabled.`,
    related: ['intelligence-modes', 'resume-selections', 'deduplication'],
    screens: ['system', 'discover', 'profile'],
  },
]

