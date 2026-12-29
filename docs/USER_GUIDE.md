# ApiOTeam User Guide

## 1. Installation & Portable Mode

### Standard Installation
Download the installer for your OS from the GitHub Releases page:
- **Windows:** `ApiOTeam_*_x64-setup.exe` (NSIS) or `ApiOTeam_*_x64_en-US.msi`
- **Linux:** `ApiOTeam_*.AppImage` or `apioteam_*.deb`
- **macOS:** `ApiOTeam_*.dmg` (Apple Silicon `aarch64` or Intel `x64`)

Verify downloads against the accompanying `SHA256SUMS.txt`.

### Portable Mode (Zero Install)
Download `ApiOTeam-<version>-windows-x64-portable.zip` (or extract any build and place an empty file named `apioteam.portable` in the same folder as `ApiOTeam.exe` / `apioteam`).
- In Portable Mode, ApiOTeam stores `bootstrap.json` and `apioteam.db` inside `./data/` next to the executable.
- You can also move your SQLite database at any time via **Settings -> Storage -> Relocate Database** (uses SQLite `VACUUM INTO` + `PRAGMA integrity_check` for zero data loss).

---

## 2. Core Workflow: Projects, Collections & Requests

ApiOTeam intentionally omits Postman's Workspaces and Environments:
1. **Project:** Top-level API workspace with Project Variables (`{{base_url}}`), default headers, timeout, TLS, and proxy defaults.
2. **Collection:** Belongs to one Project; defines Collection Variables (which override Project Variables of the same name), collection-level Auth inheritance, and TLS overrides.
3. **Request:** Belongs to one Collection; has a permanent UUIDv7, HTTP method, URL, query params, headers, auth, body, and settings.

### Drafts, Commits & Undo/Redo
- Every edit is automatically saved as a crash-recovery draft in SQLite.
- Press **`Ctrl+S`** (or click **Save**) to explicitly commit your draft into the canonical SQLite revision (`PRAGMA wal_checkpoint(PASSIVE)`).
- Clicking **Send** executes your live edited request immediately without forcing a commit or synchronization.
- Use **Save As...** (`Ctrl+Shift+S`) to save a copy under a new name or Collection with a fresh UUIDv7.
- Use **`Ctrl+Z` / `Ctrl+Shift+Z`** for crash-safe Undo/Redo.

---

## 3. Variables & Secrets

Use `{{variable_name}}` in URLs, query parameters, headers, authentication fields, and raw/form request bodies.
- **Lookup order:** Collection variable -> Project variable.
- **Inline Editing:** Hover over any highlighted `{{variable}}` to preview its resolved value (secret variables are masked). Click it to edit, create, or delete it inline.
- **Secret Variables:** Toggle the lock icon on a variable to store its value exclusively in your OS Credential Store (Windows Credential Manager, macOS Keychain, or Linux Secret Service). Secret values are **never** written to SQLite or JSON exports.

---

## 4. Portable JSON Import & Export

Click **Import / Export** in the top toolbar or right-click any Project, Collection, or Request and choose **Export JSON...**:
- Exports human-readable, versioned (`format_version: 1`) JSON files.
- Large binary bodies are written separately to `assets/<prefix>/<blake3>.bin[.zst]` with BLAKE3 verification (never Base64-inlined in JSON).
- Secrets and auth tokens are stripped (`"secret_placeholder": true`).
- Importing runs a **Preflight Collision Check** first, detecting duplicate active UUIDs and deleted tombstones and letting you choose **Skip**, **Import as Copy** (remaps UUIDv7s), or **Overwrite**.

---

## 5. Synchronization & Storage Provider Setup

Click **Sync** in the top toolbar to open the **Synchronization Center**. Synchronization is **always explicitly triggered by the user** (`Ctrl+S` only commits locally).

### Local Filesystem / Local NAS (SMB / NFS)
1. Go to **Storage Providers -> Add Storage Provider**, select **Local Filesystem** or **Local NAS / Network Share**, and enter the folder path (e.g. `\\NAS\apioteam-repo` or `/mnt/nas/apioteam`).
2. Click **Test Connection** to verify writability and inspect the lock guarantee.
3. Go to **Project Sync & Backup**, select your Project and Provider, click **Bind Project**, then click **Sync Project Now**.

### GitHub
1. Create a Personal Access Token (Fine-grained PAT with **Contents: Read and write** on the target repository, or classic PAT with `repo` scope).
2. Add a **GitHub** provider with Owner, Repo, Branch, optional subfolder, and PAT (saved in OS Keyring).
3. ApiOTeam locks projects via isolated Git refs (`refs/apiooteam/locks/<project-uuid>`) and commits all changed JSON/asset files in a single atomic Git Tree commit.

### GitLab (gitlab.com or Self-Hosted)
1. Create a Personal Access Token with `api` or `write_repository` scope.
2. Add a **GitLab** provider with your instance URL (default `https://gitlab.com`), project path (`group/repo`) or numeric ID, branch, and PAT.

### Google Drive (OAuth 2.0 PKCE — BYO OAuth App)
1. In Google Cloud Console, enable the **Google Drive API** and create an OAuth 2.0 Client ID of type **Desktop app**.
2. In ApiOTeam, add a **Google Drive** provider with your Client ID (and optional Client Secret) and save.
3. Click **Sign In (OAuth PKCE)** to authorize via your browser (`http://127.0.0.1` loopback callback). Tokens + refresh tokens are stored securely in your OS Keyring.

### Microsoft OneDrive (OAuth 2.0 PKCE — BYO App)
1. In Microsoft Entra ID (Azure Portal), register a Public Client app with redirect URI `http://localhost` / `http://127.0.0.1` and delegated permissions `Files.ReadWrite.AppFolder` (or `Files.ReadWrite`) + `offline_access`.
2. Add a **Microsoft OneDrive** provider with your Application (Client) ID and Tenant (`common` or `consumers`), save, and click **Sign In (OAuth PKCE)**.

### Dropbox (OAuth 2.0 PKCE — BYO App)
1. In the Dropbox App Console, create a Scoped App (App Folder or Full Dropbox) with permissions `files.metadata.read`, `files.content.read`, `files.content.write`, `account_info.read`, and loopback redirect URI.
2. Add a **Dropbox** provider with your App Key, save, and click **Sign In (OAuth PKCE)**.

### Apple iCloud Drive
1. Select **Apple iCloud Drive** and use the auto-detected macOS/Windows iCloud Drive folder path (enable *"Always keep on this device"* on Windows to avoid `.icloud` placeholders).
2. Because Apple offers no cross-platform REST CAS API, iCloud Drive operates with **Best-Effort Eventual** locking. Use **Scan Conflicts** in the Provider card at any time to detect iCloud conflict copies (`* 2.json`, `* (conflict)*`) or un-downloaded `.icloud` stubs.

---

## 6. Conflict Resolution & Backup-Only Mode

- **Disjoint Edits:** If Client A edits a request's URL and Client B adds a header, ApiOTeam's field-level 3-way merge merges both cleanly.
- **Conflicting Edits:** If both clients edit the same field differently, ApiOTeam **never silently overwrites**. Both versions (plus the Common Base) are preserved in **Sync Center -> Conflicts**, where you can choose:
  - **Keep Local**
  - **Keep Remote**
  - **Custom Merge...** (edit the JSON directly)
  - **Keep Both (Conflict Copy)** (keeps remote under original UUID, duplicates local with a new UUIDv7)
- **Backup-Only Mode:** Set any provider's Usage Mode to **Backup Destination Only** and click **Run Backup** to push one-way timestamped snapshots (`backups/<project-uuid>/<timestamp>/...`) without ever touching local SQLite data.
