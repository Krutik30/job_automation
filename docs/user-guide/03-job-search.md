<!-- audience: all -->
# Finding and ranking jobs

## Creating job-search profiles

A job-search profile is a named search, such as *Backend Engineer – India*.
You can have several; each finds jobs independently and all results land in
the same Discover list.

1. Open **Discover → Manage** (or *Create a search profile* when you have
   none) and click **New search profile**.
2. Fill in:
   - **Titles** you want (suggestions *From your work history* appear) and
     related titles;
   - **Skills** with their level (*Demonstrated*, *Currently learning*,
     *Interested in learning*);
   - **Locations** and work mode (*Remote*, *Hybrid*, on-site), job types;
   - **Experience** (*Any experience* or *Set manually*), salary (optional);
   - **Exclusions**: companies, keywords or seniority words you never want;
   - **Schedule**: *Daily* or *Weekly*, in addition to automatic discovery.
3. Choose the **Discovery scope**: *India* (default), *Global* or *All
   jobs*. Discover has matching **India / Global / All jobs** tabs, and each
   job shows its region (a remote job counts as India only when the posting
   says so; a job without a location is *Location unknown*).
4. Click **Create profile**. Use **Duplicate** to start a similar search and
   **Show jobs** to see only that profile's results.

Tip: discovery deliberately shows *all* relevant jobs and ranks them, rather
than hiding near-misses. Use exclusions only for things you truly never want.

## Automated job discovery

- Discovery runs automatically twice a day (by default 08:00 and 20:00 India
  time) for every enabled search profile, and whenever you click
  **Discover now** in the status bar at the top of Discover.
- The status bar shows *Running…* while a cycle is in progress and when the
  last run completed. You can keep working meanwhile; new jobs appear as they
  are processed.
- Each job is kept once even if several sites list it; the job shows every
  source it was found on. Reposts and expired postings are detected.
- After discovery, each job is analysed (AI when available, otherwise rules)
  and given a Job Fit Score.

## Understanding discovery coverage and source limitations

Job Search OS uses only sources that allow automated access: public job APIs,
company applicant-tracking boards (Greenhouse, Lever, Ashby, Recruitee,
Workable, SmartRecruiters), web search (when the administrator configured a
provider) and employer career pages that permit crawling.

It does **not** log in to sites, bypass paywalls or CAPTCHAs, or scrape
platforms that forbid it — for example LinkedIn, Naukri or Indeed listings
are only included when they reach the app through permitted channels. Some
jobs you see elsewhere will therefore be missing. If a company you care about
is missing, ask the administrator to add its careers board.

Each job card can show how it was found and, for pages read from a website,
how confident the extraction is. Always open the original posting before
applying.

## Job Fit Score and ranking

Each job gets a score from 0 to 100 that compares the job's requirements with
your profile:

| Score | Label |
|---|---|
| 75–100 | Strong fit |
| 55–74 | Good fit |
| 35–54 | Stretch |
| 0–34 | Weak fit |

The score combines skills (demonstrated counts more than listed), title and
seniority match, experience, domain and location. *Insufficient profile data*
means your profile is too thin to judge — add experience and skills. The
breakdown in the job workspace shows what helped and what is missing. The
score is a guide, not a verdict: a *Stretch* can be worth applying to.

Discover sorts by relevance and fit; use the filters (status, profile, how
recent, score) to narrow the list, and **Clear filters** to reset.

## Job workspace

Click a job to open its workspace:

- **Overview**: title, company, location, salary, sources, freshness and the
  link to the original posting.
- **Fit**: the score breakdown and a skill-by-skill comparison with the
  records that prove each skill.
- **JD analysis**: required and preferred skills, experience and
  responsibilities extracted from the job description.
- **Status**: change the status, mark **☆ Interested** (starts application
  preparation, see [Application preparation and approval](04-resumes-and-applications.md#application-preparation-and-approval)),
  or **Reject**. **Delete job** removes it from your list.
- **Notes** for yourself and **Open in Resume Studio** for a tailored resume.

**Saved jobs** lists everything you marked Interested.
