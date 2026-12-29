# ApiOTeam Security Model

Security and transparent local data ownership are core engineering requirements of ApiOTeam.

## 1. Credential & Secret Storage

- **OS Credential Store Only:** All authentication credentials (Bearer tokens, API keys, Basic passwords, JWT secrets/private keys, OAuth 1.0 secrets, OAuth 2.0 client secrets & token bundles), secret variables (`is_secret: true`), and storage provider tokens (GitHub/GitLab PATs, Google Drive/OneDrive/Dropbox OAuth bundles) are stored exclusively in the operating system's native credential store (`crates/apio-secrets` via `keyring`):
  - **Windows:** Windows Credential Manager
  - **macOS:** macOS Keychain
  - **Linux:** Secret Service API (D-Bus / GNOME Keyring / KWallet)
- **Windows Credential Manager Size Limit Mitigation:** Windows `CredWriteW` enforces a 2560-byte limit per entry. `OsKeyringStore` transparently chunks large credentials (such as RSA private keys or large OAuth 2.0 bundles) into 900-character segments with a chunk manifest so secrets never fail silently or spill into plaintext files.
- **No Plaintext Fallback:** Credentials are never written in plaintext into `apioteam.db` or JSON repository exports.

## 2. Secret Redaction & Export Hygiene

- **Default Secret Stripping:** Exporting a Project, Collection, or Request replaces every secret variable and auth credential with `"secret_placeholder": true` and `value: null`. Local keyring reference keys are stripped.
- **Log & Request Snapshot Redaction:** `SecretRedactor` in `crates/apio-secrets` tracks every resolved secret value during HTTP execution and replaces occurrences with `[REDACTED]` in request execution snapshots and diagnostic logs. Passwords, access tokens, and refresh tokens are never logged.

## 3. Transport Security (TLS, Proxies & OAuth 2.0)

- **TLS Verification On by Default:** `reqwest` uses `rustls` with native OS root certificates (`rustls-tls-native-roots`). Disabling certificate verification (`verify_tls: false`) is strictly opt-in per Project/Collection/Request for local self-signed development servers.
- **Proxy Configuration:** Supports system proxy, direct connection, or custom HTTP/HTTPS/SOCKS proxy with proxy credentials stored in the OS Keyring.
- **OAuth 2.0 PKCE Loopback Callbacks (RFC 8252):** Interactive OAuth 2.0 flows bind an ephemeral loopback listener strictly on `127.0.0.1:0` (never `0.0.0.0`), enforce PKCE `S256` code challenges, validate cryptographic CSRF `state` parameters, and shut down immediately after receiving the single callback or timing out.

## 4. WebView & Response Viewer Hardening

- **Strict Tauri CSP:** Configured in `src-tauri/tauri.conf.json` restricting script/connect origins to `'self'` and local Tauri IPC / `apio-blob://` protocols.
- **Sandboxed HTML & Markdown Previews:** HTML response previews render inside a restricted `<iframe sandbox="">` (no script execution, no same-origin access); Markdown previews escape raw HTML and disallow `javascript:` links.
- **Path Traversal Protection:** All filesystem, NAS, iCloud, and cloud storage provider paths reject `..` and absolute path components.
- **Asset Integrity:** Every binary asset downloaded during Import or Sync is verified against its declared **BLAKE3** hash before ingestion into SQLite.

## 5. Reporting a Security Vulnerability

If you discover a security vulnerability in ApiOTeam, please do not open a public issue with exploit details. Instead, report it privately via GitHub Security Advisories on `https://github.com/Harveyhase68/apiooteam`.
