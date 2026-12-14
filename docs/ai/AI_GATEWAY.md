# Multi-Provider AI Gateway

One gateway serves every AI feature. Ollama stays the default and keeps
working exactly as before. Google Gemini, OpenAI and Anthropic Claude can be
added as online providers, per task, with explicit consent, budgets and
limits.

Nothing in this milestone was compiled, run or tested against a live
provider. No paid API calls were made.

## Architecture

```mermaid
flowchart LR
    F[Features: job analysis, Resume Studio,<br/>resume import, future cover letter / interview] --> C[jobs::ollama::chat<br/>canonical request]
    C --> G[ai::gateway::execute]
    G -->|route + consent + budget + limits| O1[Ollama direct<br/>AI_EXECUTION=direct]
    G --> O2[ai_tasks queue → local / Oracle workers<br/>AI_EXECUTION=workers]
    G --> P1[Gemini API]
    G --> P2[OpenAI API]
    G --> P3[Anthropic Claude API]
    G --> U[(ai_usage: metadata only)]
```

- **One choke point.** Every feature calls `jobs::ollama::chat`, which
  hands the canonical request (system prompt, user prompt, JSON schema) to
  `ai::gateway::execute`. No feature has provider-specific code.
- **No duplicate queues.** Ollama calls use the existing direct client or
  the existing `ai_tasks` worker queue, with leases and retries.
- **Online providers** are called directly from the backend. Their answers
  are converted to the same Ollama-shaped response, so the features'
  parsing and validation are unchanged.
- **Deterministic logic stays in code and never depends on the provider:**
  the rules Job Fit score, the rules JD analyzer, career-evidence
  validation, claim verification and cover-letter assembly.

Code:
- `backend/src/ai/gateway.rs`: routing, eligibility, execution, usage.
- `backend/src/ai/providers.rs`: request and response translation.
- `backend/src/ai/crypto.rs`: key encryption.
- `backend/src/api/ai_gateway.rs`: the HTTP endpoints.

## Supported providers

| Provider | How it is called | Status |
|---|---|---|
| Ollama, Windows PC worker | `ai_tasks` queue, policy `local_only` | Existing; implemented |
| Ollama, Oracle worker | `ai_tasks` queue, policy `cloud_only` | Existing; implemented |
| Ollama, direct | Backend calls `OLLAMA_BASE_URL`. `OLLAMA_DIRECT_KIND` says whether that is local or Oracle. | Existing; implemented |
| Google Gemini | `POST …/v1beta/models/{model}:generateContent` with `x-goog-api-key`, `responseMimeType: application/json` + `responseJsonSchema` | Implemented (first online integration). Not tested live. |
| OpenAI | `POST /v1/chat/completions`, Bearer, `response_format: json_schema` (non-strict) | Implemented. Not tested live. |
| Anthropic Claude | `POST /v1/messages`, `x-api-key`, `anthropic-version: 2026-10-21`, `output_config.format` json_schema. No sampling parameters (that API version rejects them). `stop_reason: "refusal"` is handled. | Implemented. Not tested live. |

**Anthropic refusal fallback:** for models that support it (Claude Opus 5.5,
Opus 5, Sonnet 5.5, Fable 5.1/5.2), requests include
`fallbacks: "default"` with the beta header `server-side-fallback-2026-07-01`.
If a safety classifier declines, Anthropic re-runs the request on a fallback
model inside the same call. Remove it in `providers.rs`
(`ANTHROPIC_FALLBACK_MODELS`) if you don't want that.

**Default models** (editable, not hard-coded restrictions):
- Gemini: `gemini-2.5-flash`.
- Anthropic: `claude-opus-5-5`.
- OpenAI: none. Choose one after **Test connection** lists the models your
  key can use.

Prices are entered by the administrator; check each provider's pricing page.

**Adding a provider** means one entry in `providers.rs`, with its request
builder, response parser and model-list URL, plus its id in the
`ai_providers` CHECK constraint. Features don't change.

## Routing

Each task has a route (`ai_task_routes`):

| Task | Used by | Seeded mode |
|---|---|---|
| `job_analysis_bulk` | Analyses queued by searches and discovery | `ollama_default` |
| `job_analysis` | "Analyze" on one job | `ollama_default` |
| `resume` | Resume Studio: JD analysis, story, generation, section regeneration | `ollama_default` (users may choose) |
| `resume_import` | Extracting records from an uploaded resume | `ollama_default` |
| `cover_letter`, `interview` | Reserved: cover letters are rule-assembled today, and Interview Studio is not implemented. Routes exist so future features need no gateway change. | `ollama_default` (users may choose) |
| `default` | Anything else | `ollama_default` |

| Mode | Targets |
|---|---|
| `ollama_default` | Existing behaviour (`AI_EXECUTION` + worker routing policy). Strict. |
| `local_only` / `oracle_only` | Local or Oracle Ollama only. Strict. |
| `gemini_only` / `openai_only` / `anthropic_only` | That provider only. Strict. |
| `local_preferred` | Local Ollama. Then, **only if "Allow fallback" is on**, the rest of the order. |
| `cloud_preferred` | The first cloud target in the order (default: Oracle Ollama). With fallback: the other cloud targets, then local. |
| `any_available` | Every target in the order. Choosing this mode is the explicit fallback setting. |
| Per-task user choice | If the route allows it, a user's own choice (Account) is used, strictly. |

Default order: `ollama_local, ollama_oracle, gemini, openai, anthropic`.
Each route can set its own order and per-provider models.

**Strict modes never switch provider.** When a strict target is not
allowed (no consent, kill switch, budget) or fails, the call fails. The
feature then behaves as it does when AI is unavailable: rules-based results
are kept and the job can be retried.

**Recommended defaults.** Configure these in Operations; nothing forces them:

- Bulk job analysis: `ollama_default`, or `local_preferred` with fallback to
  an economical cloud model, limited by budget.
- Single job analysis: Ollama, or a stronger model per route.
- Resume tailoring and interview preparation: let users choose
  (`user_selectable`).

AI provider selection is independent of which backend a browser uses and of
job discovery settings.

## Privacy and cost controls

| Control | Where | Behaviour |
|---|---|---|
| **Kill switch** | `ONLINE_AI_ENABLED` (Configuration; default **off**) | Off means no request reaches any online provider, whatever the routes say. |
| **Per-user consent** | Account → AI and privacy | Off by default. The user allows each provider separately; turning consent off clears the list. Without consent for a provider, it is never used for that user. Tasks without a user never go online. |
| **Clear indication** | Account | What is sent, the provider's free/paid data terms with a link, and the tier the administrator declared. |
| **Minimum data** | `providers::redact` | Emails and phone numbers are removed before text leaves the backend. Prompts contain only the requesting user's job and career data (ownership rules from Milestone 5.1). Passwords, sessions and secrets are never part of prompts. |
| **Monthly budgets** | `AI_MONTHLY_BUDGET_USD` (backend), `AI_USER_MONTHLY_BUDGET_USD` (default per user), per-user override (Operations → AI usage → Set limit) | Checked before each online call against this month's estimated spend. The last request can overshoot by its own cost. |
| **Rate and concurrency limits** | Per provider | Requests per minute (per instance) and concurrent requests. A local limit hit is recorded as `rate_limited`. |
| **Retries** | Per provider (0–5) | On 429/5xx/timeouts, honouring `Retry-After` up to 20 s. |
| **Usage history** | `ai_usage` table | Task, provider, model, status, tokens, estimated cost and latency. **No prompts or responses.** |
| **Credentials** | `ai_providers` | Encrypted with AES-256-GCM (`AI_CREDENTIALS_KEY`, provider id as associated data). Write-only API. Never logged or included in `Debug` output. Environment keys (`GEMINI_API_KEY`, …) are an alternative. |
| **Connectivity test** | Operations → AI Providers | Lists models with the key. Nothing is generated or billed. |

## Provider data policies

Summaries of the providers' published terms (checked December 2026; terms
change, so follow the links). **Free and paid tiers are not equivalent.**
Set "Billing" honestly per provider; the app shows it to users.

| Provider | Training / data use | Retention | Source |
|---|---|---|---|
| Google Gemini API | **Free (unpaid) use:** prompts and responses may be used to improve Google products, and human reviewers may read them. **Paid** (Cloud project with active billing): not used to improve products. In the EEA, Switzerland and the UK, the paid-tier terms apply to all use. | Paid use: logged for a limited period for abuse detection (verify the current period on the terms page). | [Gemini API Additional Terms](https://ai.google.dev/gemini-api/terms) |
| OpenAI API | Not used to train models unless you opt in. | Abuse-monitoring logs up to 30 days. Zero data retention needs OpenAI's approval. | [Your data (OpenAI)](https://developers.openai.com/api/docs/guides/your-data) |
| Anthropic Claude API | See Anthropic's page. | See Anthropic's page; some models require 30-day retention and are not available under zero data retention. | [API and data retention (Anthropic)](https://platform.claude.com/docs/en/manage-claude/api-and-data-retention) |
| Ollama (local / Oracle) | Stays on your machines. | Stored in `ai_tasks` for 7 days, then cleared (audit A-06). | — |

## Usage dashboard

**Operations → AI usage** (admin) shows, for 1, 7, 30 or 90 days:

- requests, successes, failures, rate-limit errors, blocked calls, input and
  output tokens, estimated cost and average response time, broken down by
  provider, by model and by task;
- per user: consent, requests, cost, this month's spend, monthly limit and
  remaining amount;
- the backend's monthly budget and how much remains.

No API keys or prompts are shown.

## What can be changed where

| Setting | In the app (no restart, no frontend rebuild) | Environment (restart) |
|---|---|---|
| Kill switch, budgets, `OLLAMA_DIRECT_KIND` | Operations → Configuration → AI | Defaults |
| Providers: enable, models, limits, prices, tier, key | Operations → Configuration → AI Providers | `GEMINI_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY` (alternative to stored keys) |
| Task routes and per-task models | Operations → Configuration → AI Providers | — |
| Per-user limit | Operations → AI usage | — |
| Consent, allowed providers, own provider choice | Account (each user) | — |
| Key encryption | — | `AI_CREDENTIALS_KEY` (64 hex; changing it makes stored keys unreadable) |

## Known limitations

- **Not live-tested.** Request shapes follow each provider's
  documentation; verify with **Test connection** and one small task per
  provider before enabling routes.
- **Gemini:** current docs show both `responseJsonSchema` and the older
  `responseSchema`. The gateway sends `responseJsonSchema`; if a model
  rejects it, switch the field in `providers.rs`.
- **Bounded output:** Ollama's per-request output cap (`OLLAMA_NUM_PREDICT`)
  does not apply to online providers, which use each provider's
  `max_output_tokens`. Claude models with always-on thinking need room for
  reasoning.
- **Limits are per instance:** rate limits are in memory per backend
  instance. Budgets are checked per call against PostgreSQL, so concurrent
  calls can overshoot by the calls in flight.
- **Interview preparation and cover-letter generation** have routes but no
  AI feature yet.
