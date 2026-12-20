# Job Search OS — User Guide

The end-user manual. The same chapters are shown inside the app under
**Help → Full user guide**, next to the Help Centre's task articles
(`frontend/src/help`, see [HELP_CENTRE](../frontend/HELP_CENTRE.md)). Keep
both in step when behaviour changes. Technical and deployment documentation lives in the
other folders of `docs/` and is not part of this guide.

| Chapter | Sections |
|---|---|
| [Getting started](01-getting-started.md) | 1 Introduction · 2 Account, login and security · 3 First-time setup |
| [Your career profile](02-career-profile.md) | 4 Importing an existing resume · 5 Building and maintaining a career profile · 6 Evidence-backed skills |
| [Finding and ranking jobs](03-job-search.md) | 7 Job-search profiles · 8 Automated discovery · 9 Coverage and source limitations · 10 Job Fit Score · 11 Job workspace |
| [Resumes and applications](04-resumes-and-applications.md) | 12 Resume Studio · 13 Versions and exports · 14 Application preparation and approval · 15 Cover letters · 16 Interview preparation |
| [AI, privacy and budgets](05-ai-and-privacy.md) | 17 AI providers and models · 18 Privacy and external AI consent · 19 AI usage and budgets |
| [Compute nodes](06-compute-nodes.md) *(administrators)* | 20 Connecting a compute node · 21 Worker status |
| [Tracking your search](07-tracking.md) | 22 Notifications and application tracking |
| [Troubleshooting and FAQ](08-troubleshooting-faq.md) | 23 Troubleshooting · 24 FAQ |

## Writing rules for this guide

- Plain language; no Rust, PostgreSQL, Docker or AI-infrastructure knowledge
  assumed (chapter 6 is for administrators and is shown only to them in the app).
- Describe only what the app does today; say so when something is planned.
- Never include secrets, credentials, internal hostnames or admin-only
  procedures in chapters marked `audience: all`.
- Diagrams are plain-text so they render both on GitHub and in the app.
  Screenshots are not included yet: they must be captured from a running
  instance with demo data (never real personal data).
- Each `##` heading is a Help section; link between sections with
  `NN-chapter.md#heading-slug`.
