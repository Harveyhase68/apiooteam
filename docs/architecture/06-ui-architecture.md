# 06. Application UI Architecture

## 1. Design Philosophy & Independent Visual Identity

ApiOTeam rejects Postman's bloated workspace chrome, marketing banners, and nested navigation drawers. Its interface is designed as a **calm, dense, precision desktop developer instrument**:

- **Zero ambiguity:** The user always knows the active `Project / Collection / Request`, where the SQLite DB lives, whether an edit is `Saved`, `Modified (Draft)`, `New`, `Pending Sync`, or `Conflicted`, and whether a sync lock is active.
- **Independent Design Language ("ApiOTeam Slate & Signal"):**
  - Neutral architectural surfaces (crisp cool-neutral Light theme; low-glare deep slate Dark theme; optional System theme).
  - High-legibility sans-serif UI typography (`Inter` / system UI) paired with tabular monospace (`JetBrains Mono` / system mono) for URLs, headers, status codes, timings, JSON, and HEX dumps.
  - Semantic HTTP method badges with restrained, colorblind-friendly contrast (GET teal/emerald, POST indigo/blue, PUT amber, PATCH violet, DELETE rose, HEAD/OPTIONS/TRACE/CONNECT neutral slate).
  - Clear 1px structural borders, resizable split panes, subtle elevation only for popovers/dialogs, zero gratuitous animations.

---

## 2. Main Window Layout (3 Primary Regions + Compact Top Toolbar)

```text
┌───────────────────────────────────────────────────────────────────────────────────┐
│ TOP TOOLBAR (40px)                                                                │
│ [Project ▾] / [Collection ▾] / [Request ▾]   [+Project] [+Collection] [+Request]  │
│                                              [Sync Status ● 2 pending] [Settings] │
├──────────────────┬────────────────────────────────────────────────────────────────┤
│ A. LEFT SIDEBAR  │ B. MAIN AREA — REQUEST TABS (Dominant Canvas)                  │
│ (Resizable       │ ┌────────────────────────────────────────────────────────────┐ │
│  220–420px,      │ │ [GET Get Users ●] [POST Upload PDF ⟳] [PUT Refund]    [+] │ │
│  collapsible)    │ ├────────────────────────────────────────────────────────────┤ │
│                  │ │ Breadcrumb: Payments API / Receipts / Upload PDF  [Draft]  │ │
│ Filter...        │ │ [POST ▾] [ {{base_url}}/receipts/{{id}}         ] [Send]   │ │
│                  │ ├────────────────────────────────────────────────────────────┤ │
│ ▼ Payments API   │ │ REQUEST EDITOR                │ RESPONSE VIEWER            │ │
│   ▼ Receipts     │ │ [Params][Headers][Auth][Body] │ 200 OK · 142ms · 18.4 KB   │ │
│     POST Upload ●│ │ [Settings]                    │ [JSON ▾][Headers][Raw][HEX]│ │
│     GET List     │ │                               │ [Save Response] [Export]   │ │
│   ▶ Refunds      │ │  (Form / Raw / Binary / HEX)  │  (Syntax / Image / HEX)    │ │
│ ▶ Internal Tools │ │                               │                            │ │
│                  ├─────────────────────────────────┴────────────────────────────┤ │
│                  │ C. BOTTOM AREA — RESPONSE HISTORY (Resizable & Collapsible)  │ │
│                  │ Latest 10 responses (lazy-load older on scroll)              │ │
│                  │ • 200 OK  142ms  18.4 KB  14:28:11  [★ Example] [Open][Del] │ │
│                  │ • 401 Un  89ms   312 B    14:25:03              [Open][Del] │ │
├──────────────────┴──────────────────────────────────────────────────────────────┤
│ STATUS BAR (24px): DB: ~/.local/share/ApiOTeam/apioteam.db | Sync: Idle | UTF-8 │
└───────────────────────────────────────────────────────────────────────────────────┘
```

### Region Details

1. **Top Toolbar (Uncluttered, 40px):**
   - Quick selectors / breadcrumbs for active **Project**, **Collection**, and **Request**.
   - Direct actions: **New Project**, **New Collection**, **New Request**.
   - **Synchronization Status Pill** (Idle / Syncing / Pending count / Lock held by X / Conflict count badge -> opens Sync Drawer or Conflict Resolver).
   - **Settings** button.

2. **A. Left Sidebar — Project Tree:**
   - Strict 3-level tree: `Project -> Collection -> Request`.
   - Default sort: **newest items first** (`created_at DESC, id DESC`, matching UUIDv7 order), with optional user reorder via drag-and-drop (requests within/across collections of the same project; collections within a project).
   - Expand/collapse persistence, clear active selection highlight, inline status dots (draft dot, pending-sync icon, conflict warning icon).
   - Right-click context menus: Create child, Rename, Duplicate (new UUIDv7), Collection/Project Settings (including Variables), Export, Sync Now, Delete (creates Tombstone with confirmation).

3. **B. Main Area — Request Tabs:**
   - Occupies majority of viewport; supports horizontal or vertical Request/Response split toggle.
   - Multi-tab bar: switch, close, reorder (drag), middle-click close, keyboard navigation (`Ctrl+Tab` / `Ctrl+Shift+Tab`, configurable), close-others/close-right context menu.
   - Each tab displays HTTP method badge, request title, and exact state badge (`Draft ●`, `New ★`, `Pending Sync ⟳`, `Conflict !`).
   - Breadcrumb bar immediately above the URL bar makes the owning `Project / Collection / Request` unmistakable at all times.

4. **C. Bottom Area — Response History:**
   - Displays the **latest 10 responses** for the currently focused request by default.
   - Scrolling to the bottom triggers keyset-paginated lazy loading (`before_id`) of older responses without blocking the UI.
   - Collapsible to a thin 28px header bar and freely resizable.
   - Row actions: Open in Response Viewer, Save as Reusable Example (with custom name), Toggle Sync inclusion, Export, Import response into request history, Delete.

---

## 3. Specialized UX Flows

### 3.1 Inline `{{variable_name}}` Highlighting & Popover
- Supported inside URL bar, Query Params, Header values, Auth fields, and Raw/JSON/XML/Text request bodies.
- Visually rendered with a subtle pill highlight:
  - **Resolved (Collection scope):** tinted accent badge (indicates Collection override if Project also defines it).
  - **Resolved (Project scope):** standard neutral-accent badge.
  - **Unresolved:** amber warning underline.
  - **Secret variable:** lock icon; value masked by default (`••••••`) with explicit "Reveal" toggle inside popover.
- **Hover:** Shows a lightweight tooltip displaying resolved value (or `••••••`), defining scope (`Collection` vs `Project`), and whether it overrides a Project variable.
- **Click:** Opens a compact inline popover where the user can immediately:
  - Edit the value (updating Collection or Project variable directly),
  - Switch scope / create Collection override,
  - Create a missing variable in either Collection or Project scope,
  - Delete the variable.
- All edits flow through Rust commands; original `{{variable_name}}` text in the request is never overwritten.

### 3.2 Binary Request & Response HEX Viewer (Virtualized Streaming)
- For binary request bodies: supports file picker, drag-and-drop onto body panel, clipboard paste (where MIME/binary available), and binary file import into SQLite `blob_chunks`.
- For large responses (> 256 KiB text or any binary payload):
  - Never loads the entire payload into JS memory!
  - **HEX Viewer** uses virtualized row rendering (16 bytes/row) fetching 64 KiB byte windows on demand via `apio-blob://localhost/<blob_id>?offset=...&len=65536`.
  - **HEX Editor** (for binary request bodies) tracks sparse byte-range patches in Rust and writes patched chunks into a new SQLite blob on edit/save.
  - **Text/JSON/XML/YAML/HTML/JS/Markdown Viewer** renders formatted syntax-highlighted view for reasonable sizes (e.g., up to configurable preview threshold like 5 MiB) and offers instant **"Preview First 1 MiB / Stream Search / Switch to HEX / Export to File"** controls for massive payloads so the UI never freezes.
  - **Image Viewer** streams directly from `apio-blob://localhost/<blob_id>` into an `<img>` element with zoom/dimensions/MIME metadata.

### 3.3 Save, Undo/Redo, Dirty State & Close Confirmation
- Visual state machine per entity:
  - `Clean`: Matches last committed SQLite row and last synced baseline.
  - `New`: Created, not yet committed via `CTRL+S`.
  - `Modified (Draft)`: Auto-persisted in `entity_drafts`, differs from committed row.
  - `Pending Sync`: Committed locally (`CTRL+S`), ahead of `sync_entity_baselines`.
  - `Conflicted`: Unresolved `sync_conflicts` record exists.
- `CTRL+Z` / `CTRL+Shift+Z` (or `CTRL+Y`): Undo/Redo backed by the per-entity edit history stack.
- `CTRL+S`: Commits active draft to canonical SQLite row, flushes WAL checkpoint, updates badge.
- Closing a tab, switching/closing a project with uncommitted drafts, or quitting the app with uncommitted drafts triggers a clean native-styled dialog:
  - **Save & Commit** (commits drafts, checkpoints DB, then closes)
  - **Keep Drafts for Next Launch** (preserves drafts in SQLite `entity_drafts` and closes safely — zero data loss)
  - **Discard Uncommitted Changes** (reverts to last committed revision after confirmation)
  - **Cancel**

### 3.4 Conflict Resolution Modal
- Triggered from the Sync Status badge or automatically after sync if conflicts are detected.
- Displays a 3-pane / side-by-side structural diff (`Base` vs `Local` vs `Remote`) highlighting changed fields (URL, method, headers, body hash/content, variables).
- Clear action buttons: **Keep Local**, **Keep Remote**, **Merge & Save**, **Keep Both (Duplicate Local)**.

---

## 4. Frontend State & Module Architecture

To strictly obey Rule #2 & #3 (no duplicated business logic, no complex logic in React components):

```text
src/
├── app/
│   ├── App.tsx                    # Top-level shell & theme provider
│   ├── ShortcutProvider.tsx       # Configurable global shortcut engine
│   └── ErrorBoundary.tsx          # Crash-safe UI recovery boundary
├── ipc/
│   ├── commands.ts                # Typed wrappers around invoke()
│   ├── events.ts                  # Typed Tauri event subscriptions (sync, http progress)
│   └── types.ts                   # Auto-generated TS types from Rust domain DTOs
├── stores/
│   ├── useUiStore.ts              # Tabs, active selection, split sizes, theme, collapsed panels
│   ├── useTreeStore.ts            # Cached lightweight tree projection (updated via Rust events)
│   └── useSyncStore.ts            # Live sync state, lock indicator, conflict count
├── components/                    # Pure presentational primitives (Button, SplitPane, Tree, Modal, Tabs, Badge)
└── features/
    ├── toolbar/                   # Top toolbar & quick switchers
    ├── sidebar/                   # Project tree, drag-and-drop, context menus
    ├── request-editor/            # URL bar, variable popover, headers, auth, body, HEX editor
    ├── response-viewer/           # Format switcher, syntax view, headers/raw, timing, image, HEX viewer
    ├── response-history/          # Bottom panel, infinite scroll keyset pagination
    ├── sync/                      # Sync status drawer, conflict resolver, import/export wizards
    └── settings/                  # Storage/DB relocation, providers, appearance, shortcuts
```

### Frontend Stack Details
- **React 19** + **TypeScript** (strict mode).
- **Tailwind CSS 4** (CSS-first `@theme` design tokens for Light/Dark themes).
- **Code Editor:** CodeMirror 6 (lightweight, modular, first-class support for custom `{{variable}}` decoration widgets + hover/click popovers, JSON/XML/YAML/JS/HTML/Markdown syntax highlighting, much lighter than Monaco).
- **State:** Zustand (minimal boilerplate, fine-grained selectors so editing a request body never re-renders the sidebar or response history).
- **Testing:** Vitest + React Testing Library for UI components, shortcut bindings, and store reducers.

---

## 5. Configurable Keyboard Shortcuts (Defaults)

All shortcuts are user-remappable in **Settings -> Keyboard Shortcuts** and persisted in `app_settings`:

| Action | Default (Windows / Linux) | Default (macOS) |
|---|---|---|
| New Project | `Ctrl+Shift+P` | `Cmd+Shift+P` |
| New Collection | `Ctrl+Shift+N` | `Cmd+Shift+N` |
| New Request | `Ctrl+N` | `Cmd+N` |
| Save / Commit | `Ctrl+S` | `Cmd+S` |
| Send Request | `Ctrl+Enter` | `Cmd+Enter` |
| Next Tab | `Ctrl+Tab` | `Ctrl+Tab` |
| Previous Tab | `Ctrl+Shift+Tab` | `Ctrl+Shift+Tab` |
| Close Tab | `Ctrl+W` | `Cmd+W` |
| Undo / Redo | `Ctrl+Z` / `Ctrl+Shift+Z` | `Cmd+Z` / `Cmd+Shift+Z` |
| Toggle Response History | `Ctrl+J` | `Cmd+J` |
| Open Settings | `Ctrl+,` | `Cmd+,` |
