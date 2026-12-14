# Mobile, PWA and Cross-Device Access

## Responsive design

One React app; layouts change at 760 px.

| Area | Desktop | Phone |
|---|---|---|
| Navigation | Sticky sidebar | Header with ☰ menu (full navigation) + bottom bar (Inbox, Sources, Resume, Profile, More) |
| Job Inbox | List rows, toolbar in one line | Cards with 44 px actions, two-column filters, full-width search |
| Job workspace | Side panel | Full-screen sheet, scrollable tabs, sticky action bar (status, shortlist, reject, analyze, apply) |
| Source Management | Card grid | Single column, segmented filter |
| Resume Studio | Existing layout | Existing ≤ 600/850 px rules (viewing works; heavy editing is best on desktop) |

Inputs use ≥ 16 px text on phones (no iOS zoom), safe-area insets are
respected, and Escape closes the workspace on desktop.

## PWA

- `frontend/public/manifest.webmanifest`, icons in `frontend/public/icons/`
  (192, 512, maskable 512, Apple touch). Generated placeholders; replace with
  final artwork any time.
- `frontend/public/sw.js`, registered only in production builds
  (`src/pwa.ts`). It caches **only the static shell** (`index.html`, hashed
  `/assets/*`, icons). `/api/*` is never cached — career data, jobs, resumes
  and exports always come from the backend.
- Offline: the shell opens and shows "You are offline… searching, saving,
  analysis and exports need the backend". Nothing claims to work offline.
- Installability needs a production build served from a secure context
  (`localhost`, or HTTPS from another device). The Vite dev server does not
  register the service worker.

Verify: `npm run build`, `npm run preview`, open `http://localhost:4173`,
DevTools → Application → Manifest / Service workers, then toggle Offline.

## Cross-device architecture

Both devices use the same backend and the one PostgreSQL database; there is
no mobile backend. PostgreSQL stays bound to the PC and must never be exposed.

**The API has no authentication**, so phone access must stay on a private,
trusted path:

- **Same Wi-Fi (development only):** run the frontend with
  `npm run dev -- --host` (Vite binds to all interfaces and proxies `/api` to
  the backend on `127.0.0.1:3000`, which stays local). Open
  `http://<pc-lan-name-or-ip>:5173` on the phone. Anyone on that network can
  then use the app: do this only on a network you trust. Service worker /
  install will not work over plain HTTP on a LAN address.
- **Future secure remote access (not implemented):** put both devices on a
  private VPN/mesh network (e.g. WireGuard or a tailnet) with HTTPS
  terminated by a local reverse proxy, **and** add API authentication
  (token or session) plus Host/Origin checks before binding to anything but
  localhost. Do not port-forward the backend or PostgreSQL.

No LAN IP is hardcoded anywhere; the frontend calls the relative `/api/v1`.
