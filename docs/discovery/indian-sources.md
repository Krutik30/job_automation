# Indian Job Sources and Known Source Restrictions

Evaluated December 2026 for a personal, local, single-user app. Only official
APIs, permitted feeds or documented partner routes were considered. No
scraping, login/CAPTCHA/anti-bot bypass or browser automation is used.

## Verdicts

| Site | Public API | Permitted feed | Partner route usable by an individual | Terms bar automated collection | Status in the app |
|---|---|---|---|---|---|
| Naukri | No | No | No | Yes | Manual link only |
| Foundit (Monster India) | No | No | No | Unverified (terms page not reachable) | Manual link only |
| TimesJobs | No | No | No | Unverified | Manual link only |
| iimjobs | No | No | No | Yes (robots excluded technically) | Manual link only |
| Hirist | No | No | No | Unverified | Manual link only |
| Instahyre | No | No | ATS integrations for subscribed employers | Unverified | Partner-only |
| Cutshort | Paid recruiter API (sourcing candidates) | No | No | Yes | Partner-only |
| Wellfound | Former AngelList API gone | No | No | Unverified | Manual link only |
| Freshersworld | No | No | No | Personal use only (excerpt) | Manual link only |
| Internshala | No | No | No | Yes | Manual link only |
| LinkedIn Jobs | Job *Posting* API for Talent Solutions partners | No | No | Yes | Partner-only |
| Indeed India | Publisher/search API retired; Job Sync / Sponsored Jobs for partners | No | No | Personal job-seeking use only | Partner-only |

Terms/docs URLs are in the catalog (`backend/src/jobs/catalog.rs`,
`reference_url`) and shown in Source Management. Some terms pages refused
automated fetches during evaluation; re-check them if a site publishes an API.

**Manual link only** means: open the site yourself, then save a job with
"Import from a job URL" (works when the posting page is publicly reachable
and exposes structured data) or add it manually. The app never fetches these
sites on its own.

## Milestone 3 additions

| Provider | Status |
|---|---|
| Adzuna (India-wide API) | Integrated — credentials required (`ADZUNA_APP_ID`, `ADZUNA_APP_KEY`) |
| Jooble (India-wide API) | Integrated — credentials required (`JOOBLE_API_KEY`) |
| Careerjet | Provider pending (partner key; per-request end-user IP/user agent; docs not verifiable) |
| Youth4work | Provider pending (public tools API; schema/terms not verifiable) |

Details: [automated-discovery.md](automated-discovery.md).

## What is integrated for India

Besides the Adzuna and Jooble APIs above (free keys), India coverage comes
from **company careers boards** whose vendors publish documented,
unauthenticated job APIs:

| Platform | Endpoint | Docs |
|---|---|---|
| Greenhouse | `boards-api.greenhouse.io/v1/boards/{board}/jobs?content=true` | developers.greenhouse.io/job-board.html |
| Lever | `api.lever.co/v0/postings/{company}?mode=json` | github.com/lever/postings-api |
| Ashby | `api.ashbyhq.com/posting-api/job-board/{org}` | developers.ashbyhq.com |
| Recruitee (new) | `{company}.recruitee.com/api/offers/` | docs.recruitee.com/reference/offers |
| Workable (new) | `www.workable.com/api/accounts/{subdomain}?details=true` | workable.readme.io/reference/jobs-1 |
| SmartRecruiters | `api.smartrecruiters.com/v1/companies/{company}/postings` (+ `/{id}` for details) | developers.smartrecruiters.com/docs/posting-api |

Import from **Source Management → Import a company careers board** with a
location such as `India`, `Bengaluru` or `Delhi NCR`. Locations are matched
with Indian city aliases (Bangalore/Bengaluru, Gurgaon/Gurugram, Delhi NCR →
Delhi/Noida/Gurugram/Ghaziabad/Faridabad, Bombay/Mumbai…).

SmartRecruiters also has a public Posting API, but descriptions need one extra
request per posting; it is a candidate for a later adapter.

## Filter support (honest matrix)

| Filter | Feeds (Remotive, Jobicy, Remote OK) | Company boards |
|---|---|---|
| Keywords / title | Server-side (Remotive, Jobicy: 1 term per request); local otherwise | Local (title) |
| India-wide / city | Local; feeds are remote-only, location = candidate region | Local, alias-aware |
| Remote / hybrid / onsite | Local (feeds are remote) | Local; structured where the platform provides it |
| Experience range | Local, from the description (profiles) | Local (profiles) |
| Employment type | Local, when provided | Local, when provided |
| Posting freshness | Local (`max_age_days`) when a date is provided | Same |
| Company | Local (preferred/excluded) | One company per import |
| Salary | Local, only when the source publishes it (Recruitee, Ashby, some feeds) | Same |

No source supports server-side city, experience or salary filters, so none
is claimed.
