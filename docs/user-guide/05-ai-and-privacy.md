<!-- audience: all -->
# AI, privacy and budgets

## AI providers and models

Job Search OS works without AI: discovery, rules-based scoring, the fit
breakdown, resume validation and cover letters all run without it. AI makes
job analysis, resume writing and resume import better.

AI can run in two kinds of places, chosen by the administrator per task (job
analysis, resume writing, resume import):

- **Private AI (Ollama)** on the server or on a connected computer (a
  *compute node*). Your data stays inside your Job Search OS.
- **Online AI providers** — Google Gemini, OpenAI or Anthropic Claude — used
  only when the administrator enabled them **and** you allowed that provider.

Some servers run with **AI switched off** (for example a small cloud
server). Then nothing is sent to any AI; every feature uses its rules-based
or manual option, and buttons that need AI say so. **System configuration**
shows whether AI is available on the backend you use. A phone never needs a
model of its own.

By default the app runs in **hybrid** mode: its own rules analyse every job,
and AI is only asked about parts of a job description the rules could not
work out — never just because a job scores low. Optional **search by
meaning** (embeddings) can help find related records; it never proves a
skill. See **Help → Rules, hybrid and AI-enhanced processing**.

When a task is set to a single provider, it uses only that provider; if it is
not available the app falls back to its rules-only result rather than sending
your data somewhere else. Which provider answered does not change how claims
are checked: evidence validation is the same for every model.

## Privacy and external AI consent

Open **Account → AI and privacy**:

- **Allow my career data to be sent to the online AI providers I select** is off by default. While it is off, none
  of your data is ever sent to an online provider.
- If you turn it on, choose which providers you allow. Each provider shows
  what it does with data, including the difference between free and paid
  tiers and a link to its terms.
- You can choose a preferred provider for tasks where the administrator lets
  users choose.
- Turning consent off removes all provider choices immediately.

What is sent when you allow a provider: only the text needed for that one
task — for example your resume text for import, or the job description and
the relevant parts of your profile for a tailored resume. Email addresses
and phone numbers are removed first. Other users' data, passwords and
sign-in information are never sent.

## AI usage and budgets

- **Account → AI and privacy** shows your online AI spending this month and
  your monthly limit.
- When you reach your limit (or the whole system reaches its budget), online
  AI stops for the rest of the month; private AI and rules keep working.
- Costs are estimates based on the provider prices the administrator
  entered. Requests to private AI (Ollama) cost nothing per request.
- Administrators see usage per provider, model, task and user in
  **Operations → AI usage**, without seeing prompts or results.
