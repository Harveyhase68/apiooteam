import { useEffect, useRef, useState } from "react";
import { Eye, EyeOff, KeyRound, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import { api, isTauriRuntime } from "../../ipc/commands";
import type {
  AuthConfigDto,
  JwtAlgorithm,
  OAuth1SignatureMethod,
  OAuth2GrantType,
  OAuth2TokenStatusDto,
  PkceMethod,
  SecretRef,
} from "../../ipc/types";

interface AuthEditorProps {
  requestId: string;
  auth: AuthConfigDto;
  onChange: (next: AuthConfigDto) => void;
  onNotify: (msg: string) => void;
}

function makeAuthSecretRef(requestId: string, suffix: string): SecretRef {
  return {
    scope: "request_auth",
    key: `auth:${requestId}:${suffix}`,
  };
}

function SecretField({
  label,
  secretRef,
  placeholder,
  onSaved,
}: {
  label: string;
  secretRef: SecretRef;
  placeholder?: string;
  onSaved: (msg: string) => void;
}) {
  const [hasStored, setHasStored] = useState(false);
  const [value, setValue] = useState("");
  const [revealed, setRevealed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [inlineError, setInlineError] = useState<string | null>(null);
  const [dirty, setDirty] = useState(false);
  const saveTimerRef = useRef<number | null>(null);

  useEffect(() => {
    setValue("");
    setRevealed(false);
    setDirty(false);
    setInlineError(null);
    if (!isTauriRuntime()) return;
    let active = true;
    api
      .hasSecretValue(secretRef)
      .then((exists) => {
        if (active) setHasStored(exists);
      })
      .catch((err) => {
        if (active) {
          setHasStored(false);
          setInlineError(`OS Keyring check failed: ${String(err)}`);
        }
      });
    return () => {
      active = false;
      if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
    };
  }, [secretRef.key]);

  const persistNow = async (nextVal: string) => {
    if (!isTauriRuntime() || !nextVal) return;
    setBusy(true);
    setInlineError(null);
    try {
      await api.setSecretValue(secretRef, nextVal);
      setHasStored(true);
      setDirty(false);
      onSaved(`Stored ${label} securely in OS Credential Store.`);
    } catch (err) {
      const msg = String(err);
      setInlineError(msg);
      onSaved(`OS Keyring error: ${msg}`);
    } finally {
      setBusy(false);
    }
  };

  const handleChange = (nextVal: string) => {
    setValue(nextVal);
    setDirty(true);
    setInlineError(null);
    if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
    if (nextVal.length > 0) {
      saveTimerRef.current = window.setTimeout(() => {
        persistNow(nextVal);
      }, 300);
    }
  };

  const handleToggleReveal = async () => {
    if (revealed) {
      setRevealed(false);
      return;
    }
    if (!value && hasStored && isTauriRuntime()) {
      setBusy(true);
      setInlineError(null);
      try {
        const stored = await api.revealSecretValue(secretRef);
        if (stored !== null) {
          setValue(stored);
          setDirty(false);
        }
      } catch (err) {
        setInlineError(String(err));
      } finally {
        setBusy(false);
      }
    }
    setRevealed(true);
  };

  const handleClear = async () => {
    if (!isTauriRuntime()) return;
    if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
    setBusy(true);
    setInlineError(null);
    try {
      await api.deleteSecretValue(secretRef);
      setHasStored(false);
      setValue("");
      setDirty(false);
      setRevealed(false);
      onSaved(`Cleared ${label} from OS Credential Store.`);
    } catch (err) {
      setInlineError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-1">
      <div className="flex items-center justify-between text-[11px]">
        <span className="flex items-center gap-1 font-medium text-[var(--text-secondary)]">
          <KeyRound className="h-3 w-3 text-amber-500" /> {label}
        </span>
        {dirty ? (
          <span className="text-[10px] font-medium text-amber-600 dark:text-amber-400">
            Saving to OS Keyring...
          </span>
        ) : hasStored ? (
          <span className="text-[10px] font-medium text-teal-600 dark:text-teal-400">
            Stored in OS Keyring
          </span>
        ) : null}
      </div>
      <div className="flex items-center gap-1.5">
        <input
          type={revealed ? "text" : "password"}
          value={value}
          onChange={(e) => handleChange(e.target.value)}
          onBlur={() => {
            if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
            if (dirty && value) persistNow(value);
          }}
          placeholder={
            hasStored
              ? "•••••••••••••••• (stored in OS Keyring — type to replace)"
              : placeholder ?? "Enter secret (auto-saved to OS Keyring)..."
          }
          className="font-mono-tabular flex-1 rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-xs outline-none focus:border-[var(--accent)]"
        />
        <button
          type="button"
          disabled={busy || (!hasStored && !value)}
          onClick={handleToggleReveal}
          title={revealed ? "Hide secret" : "Reveal secret from OS Keyring"}
          className="rounded border border-[var(--border-subtle)] p-1.5 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] disabled:opacity-40"
        >
          {revealed ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
        </button>
        <button
          type="button"
          disabled={busy || !value}
          onClick={() => persistNow(value)}
          className="rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2.5 py-1.5 text-xs font-medium hover:bg-[var(--bg-hover)] disabled:opacity-40"
        >
          Store
        </button>
        {hasStored && (
          <button
            type="button"
            disabled={busy}
            onClick={handleClear}
            title="Delete secret from OS Keyring"
            className="rounded p-1.5 text-[var(--danger)] hover:bg-rose-500/10"
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        )}
      </div>
      {inlineError && (
        <div className="rounded border border-rose-500/40 bg-rose-500/10 px-2 py-1 text-[11px] text-[var(--danger)]">
          {inlineError}
        </div>
      )}
    </div>
  );
}

export function AuthEditor({
  requestId,
  auth,
  onChange,
  onNotify,
}: AuthEditorProps) {
  const [oauth2Status, setOauth2Status] =
    useState<OAuth2TokenStatusDto | null>(null);
  const [oauth2Busy, setOauth2Busy] = useState(false);

  const oauth2CacheRef =
    auth.type === "o_auth2" ? auth.token_cache_ref : null;

  useEffect(() => {
    if (!oauth2CacheRef || !isTauriRuntime()) {
      setOauth2Status(null);
      return;
    }
    api
      .oauth2GetTokenStatus(oauth2CacheRef)
      .then(setOauth2Status)
      .catch(() => setOauth2Status(null));
  }, [oauth2CacheRef?.key]);

  const handleTypeChange = (type: AuthConfigDto["type"]) => {
    switch (type) {
      case "none":
        onChange({ type: "none" });
        break;
      case "inherit_from_collection":
        onChange({ type: "inherit_from_collection" });
        break;
      case "api_key":
        onChange({
          type: "api_key",
          key_name: "X-API-Key",
          placement: "header",
          value_ref: makeAuthSecretRef(requestId, "api_key"),
        });
        break;
      case "basic":
        onChange({
          type: "basic",
          username: "",
          password_ref: makeAuthSecretRef(requestId, "basic_password"),
        });
        break;
      case "bearer":
        onChange({
          type: "bearer",
          token_ref: makeAuthSecretRef(requestId, "bearer_token"),
          prefix: "Bearer",
        });
        break;
      case "jwt_bearer":
        onChange({
          type: "jwt_bearer",
          algorithm: "hs256",
          payload_json: '{\n  "sub": "1234567890",\n  "iat": 1700000000\n}',
          headers_json: null,
          secret_or_private_key_ref: makeAuthSecretRef(requestId, "jwt_secret"),
          secret_is_base64: false,
          add_to: "header",
          header_prefix: "Bearer",
        });
        break;
      case "o_auth1":
        onChange({
          type: "o_auth1",
          signature_method: "hmac_sha256",
          consumer_key: "",
          consumer_secret_ref: makeAuthSecretRef(
            requestId,
            "oauth1_consumer_secret",
          ),
          access_token: null,
          token_secret_ref: makeAuthSecretRef(
            requestId,
            "oauth1_token_secret",
          ),
          callback_url: null,
          realm: null,
          add_params_to_header: true,
        });
        break;
      case "o_auth2":
        onChange({
          type: "o_auth2",
          grant_type: "authorization_code_pkce",
          auth_url: "",
          token_url: "",
          client_id: "",
          client_secret_ref: makeAuthSecretRef(
            requestId,
            "oauth2_client_secret",
          ),
          redirect_uri: null,
          scopes: [],
          use_pkce: true,
          pkce_method: "s256",
          audience: null,
          token_cache_ref: makeAuthSecretRef(requestId, "oauth2_token_cache"),
          header_prefix: "Bearer",
        });
        break;
    }
  };

  return (
    <div className="space-y-4 p-3 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <label className="flex items-center gap-2">
          <span className="font-medium text-[var(--text-secondary)]">
            Auth Type:
          </span>
          <select
            aria-label="Authentication type"
            value={auth.type}
            onChange={(e) =>
              handleTypeChange(e.target.value as AuthConfigDto["type"])
            }
            className="rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-xs outline-none focus:border-[var(--accent)]"
          >
            <option value="none">No Auth</option>
            <option value="inherit_from_collection">
              Inherit from Collection
            </option>
            <option value="api_key">API Key</option>
            <option value="basic">Basic Auth</option>
            <option value="bearer">Bearer Token</option>
            <option value="jwt_bearer">JWT Bearer</option>
            <option value="o_auth1">OAuth 1.0</option>
            <option value="o_auth2">OAuth 2.0 (PKCE / Client Credentials)</option>
          </select>
        </label>

        <span className="flex items-center gap-1 text-[11px] text-[var(--text-muted)]">
          <ShieldCheck className="h-3.5 w-3.5 text-teal-500" />
          Secrets stay in OS Keyring &amp; are excluded from JSON exports
        </span>
      </div>

      {auth.type === "none" && (
        <p className="text-[var(--text-muted)]">
          This request sends no automatic authentication headers or parameters.
        </p>
      )}

      {auth.type === "inherit_from_collection" && (
        <p className="text-[var(--text-muted)]">
          Uses the parent Collection&apos;s default authentication configuration
          at execution time.
        </p>
      )}

      {auth.type === "api_key" && (
        <div className="grid max-w-xl grid-cols-1 gap-3">
          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Key Name
              </span>
              <input
                value={auth.key_name}
                onChange={(e) => onChange({ ...auth, key_name: e.target.value })}
                className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Add To
              </span>
              <select
                value={auth.placement}
                onChange={(e) =>
                  onChange({
                    ...auth,
                    placement: e.target.value as "header" | "query",
                  })
                }
                className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
              >
                <option value="header">Header</option>
                <option value="query">Query Parameter</option>
              </select>
            </label>
          </div>
          <SecretField
            label="API Key Value"
            secretRef={auth.value_ref}
            onSaved={onNotify}
          />
        </div>
      )}

      {auth.type === "basic" && (
        <div className="max-w-xl space-y-3">
          <label className="block">
            <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
              Username
            </span>
            <input
              value={auth.username}
              onChange={(e) => onChange({ ...auth, username: e.target.value })}
              placeholder="username or {{api_user}}"
              className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
            />
          </label>
          <SecretField
            label="Password"
            secretRef={auth.password_ref}
            onSaved={onNotify}
          />
        </div>
      )}

      {auth.type === "bearer" && (
        <div className="max-w-xl space-y-3">
          <label className="block">
            <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
              Header Prefix
            </span>
            <input
              value={auth.prefix ?? "Bearer"}
              onChange={(e) => onChange({ ...auth, prefix: e.target.value })}
              className="font-mono-tabular w-44 rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
            />
          </label>
          <SecretField
            label="Bearer Token"
            secretRef={auth.token_ref}
            onSaved={onNotify}
          />
        </div>
      )}

      {auth.type === "jwt_bearer" && (
        <div className="max-w-2xl space-y-3">
          <div className="grid grid-cols-3 gap-3">
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Algorithm
              </span>
              <select
                value={auth.algorithm}
                onChange={(e) =>
                  onChange({
                    ...auth,
                    algorithm: e.target.value as JwtAlgorithm,
                  })
                }
                className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2 py-1.5 outline-none focus:border-[var(--accent)]"
              >
                {["hs256", "hs384", "hs512", "rs256", "rs384", "rs512", "es256", "es384"].map(
                  (alg) => (
                    <option key={alg} value={alg}>
                      {alg.toUpperCase()}
                    </option>
                  ),
                )}
              </select>
            </label>
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Add To
              </span>
              <select
                value={auth.add_to}
                onChange={(e) =>
                  onChange({
                    ...auth,
                    add_to: e.target.value as "header" | "query",
                  })
                }
                className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2 py-1.5 outline-none"
              >
                <option value="header">Request Header</option>
                <option value="query">Query Param (token)</option>
              </select>
            </label>
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Header Prefix
              </span>
              <input
                value={auth.header_prefix}
                onChange={(e) =>
                  onChange({ ...auth, header_prefix: e.target.value })
                }
                className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2 py-1.5 outline-none"
              />
            </label>
          </div>

          <SecretField
            label="Signing Secret / Private Key PEM"
            secretRef={auth.secret_or_private_key_ref}
            onSaved={onNotify}
          />

          <label className="flex items-center gap-2 text-[11px]">
            <input
              type="checkbox"
              checked={auth.secret_is_base64}
              onChange={(e) =>
                onChange({ ...auth, secret_is_base64: e.target.checked })
              }
            />
            <span>Secret is Base64-encoded</span>
          </label>

          <label className="block">
            <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
              Payload Claims (JSON, supports {"{{variables}}"})
            </span>
            <textarea
              rows={5}
              value={auth.payload_json}
              onChange={(e) =>
                onChange({ ...auth, payload_json: e.target.value })
              }
              className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] p-2 text-xs outline-none focus:border-[var(--accent)]"
            />
          </label>
        </div>
      )}

      {auth.type === "o_auth1" && (
        <div className="max-w-2xl space-y-3">
          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Signature Method
              </span>
              <select
                value={auth.signature_method}
                onChange={(e) =>
                  onChange({
                    ...auth,
                    signature_method: e.target.value as OAuth1SignatureMethod,
                  })
                }
                className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2 py-1.5"
              >
                <option value="hmac_sha256">HMAC-SHA256</option>
                <option value="hmac_sha1">HMAC-SHA1</option>
                <option value="plaintext">PLAINTEXT</option>
              </select>
            </label>
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Consumer Key
              </span>
              <input
                value={auth.consumer_key}
                onChange={(e) =>
                  onChange({ ...auth, consumer_key: e.target.value })
                }
                className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
              />
            </label>
          </div>
          <SecretField
            label="Consumer Secret"
            secretRef={auth.consumer_secret_ref}
            onSaved={onNotify}
          />
          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Access Token (Optional)
              </span>
              <input
                value={auth.access_token ?? ""}
                onChange={(e) =>
                  onChange({
                    ...auth,
                    access_token: e.target.value || null,
                  })
                }
                className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Realm (Optional)
              </span>
              <input
                value={auth.realm ?? ""}
                onChange={(e) =>
                  onChange({ ...auth, realm: e.target.value || null })
                }
                className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
              />
            </label>
          </div>
          {auth.token_secret_ref && (
            <SecretField
              label="Token Secret (Optional)"
              secretRef={auth.token_secret_ref}
              onSaved={onNotify}
            />
          )}
          <label className="flex items-center gap-2 text-[11px]">
            <input
              type="checkbox"
              checked={auth.add_params_to_header}
              onChange={(e) =>
                onChange({ ...auth, add_params_to_header: e.target.checked })
              }
            />
            <span>Send OAuth parameters in Authorization header</span>
          </label>
        </div>
      )}

      {auth.type === "o_auth2" && (
        <div className="max-w-2xl space-y-3">
          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Grant Type
              </span>
              <select
                value={auth.grant_type}
                onChange={(e) => {
                  const gt = e.target.value as OAuth2GrantType;
                  onChange({
                    ...auth,
                    grant_type: gt,
                    use_pkce: gt === "authorization_code_pkce",
                  });
                }}
                className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2 py-1.5"
              >
                <option value="authorization_code_pkce">
                  Authorization Code + PKCE
                </option>
                <option value="authorization_code">Authorization Code</option>
                <option value="client_credentials">Client Credentials</option>
              </select>
            </label>
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                PKCE Method
              </span>
              <select
                disabled={!auth.use_pkce}
                value={auth.pkce_method}
                onChange={(e) =>
                  onChange({
                    ...auth,
                    pkce_method: e.target.value as PkceMethod,
                  })
                }
                className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2 py-1.5 disabled:opacity-40"
              >
                <option value="s256">SHA-256 (S256)</option>
                <option value="plain">Plain</option>
              </select>
            </label>
          </div>

          {auth.grant_type !== "client_credentials" && (
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Authorization URL
              </span>
              <input
                value={auth.auth_url ?? ""}
                onChange={(e) =>
                  onChange({ ...auth, auth_url: e.target.value || null })
                }
                placeholder="https://provider.example/oauth/authorize"
                className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
              />
            </label>
          )}

          <label className="block">
            <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
              Access Token URL
            </span>
            <input
              value={auth.token_url}
              onChange={(e) => onChange({ ...auth, token_url: e.target.value })}
              placeholder="https://provider.example/oauth/token"
              className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
            />
          </label>

          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Client ID
              </span>
              <input
                value={auth.client_id}
                onChange={(e) =>
                  onChange({ ...auth, client_id: e.target.value })
                }
                className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                Scopes (space-separated)
              </span>
              <input
                value={auth.scopes.join(" ")}
                onChange={(e) =>
                  onChange({
                    ...auth,
                    scopes: e.target.value
                      .split(/\s+/)
                      .map((s) => s.trim())
                      .filter(Boolean),
                  })
                }
                placeholder="openid profile email"
                className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
              />
            </label>
          </div>

          {auth.client_secret_ref && (
            <SecretField
              label="Client Secret (Optional for PKCE)"
              secretRef={auth.client_secret_ref}
              onSaved={onNotify}
            />
          )}

          {/* Token Cache Controls */}
          <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-2.5">
            <div className="text-[11px]">
              {oauth2Status?.has_token ? (
                <span className="font-medium text-teal-600 dark:text-teal-400">
                  Token cached in OS Keyring
                  {oauth2Status.expires_at
                    ? ` (expires ${new Date(oauth2Status.expires_at).toLocaleTimeString()})`
                    : ""}
                  {oauth2Status.has_refresh_token ? " · auto-refresh ready" : ""}
                </span>
              ) : (
                <span className="text-[var(--text-muted)]">
                  No access token cached yet
                </span>
              )}
            </div>

            <div className="flex items-center gap-1.5">
              <button
                type="button"
                disabled={oauth2Busy || !auth.token_url || !auth.client_id}
                onClick={async () => {
                  if (!isTauriRuntime()) return;
                  setOauth2Busy(true);
                  try {
                    const status =
                      auth.grant_type === "client_credentials"
                        ? await api.oauth2FetchClientCredentials({
                            tokenUrl: auth.token_url,
                            clientId: auth.client_id,
                            clientSecretRef: auth.client_secret_ref,
                            scopes: auth.scopes,
                            audience: auth.audience,
                            tokenCacheRef: auth.token_cache_ref,
                          })
                        : await api.oauth2StartAuthCodePkce({
                            authUrl: auth.auth_url ?? "",
                            tokenUrl: auth.token_url,
                            clientId: auth.client_id,
                            clientSecretRef: auth.client_secret_ref,
                            scopes: auth.scopes,
                            usePkce: auth.use_pkce,
                            pkceMethod: auth.pkce_method,
                            audience: auth.audience,
                            tokenCacheRef: auth.token_cache_ref,
                          });
                    setOauth2Status(status);
                    onNotify("OAuth 2.0 access token stored in OS Keyring.");
                  } catch (err) {
                    onNotify(`OAuth 2.0 failed: ${String(err)}`);
                  } finally {
                    setOauth2Busy(false);
                  }
                }}
                className="flex items-center gap-1 rounded bg-[var(--accent)] px-2.5 py-1 text-xs font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
              >
                <RefreshCw className={`h-3 w-3 ${oauth2Busy ? "animate-spin" : ""}`} />
                {oauth2Busy ? "Authorizing..." : "Get New Access Token"}
              </button>

              {oauth2Status?.has_token && (
                <button
                  type="button"
                  onClick={async () => {
                    if (!isTauriRuntime()) return;
                    await api.oauth2ClearTokenCache(auth.token_cache_ref);
                    setOauth2Status({
                      has_token: false,
                      is_expired: false,
                      expires_at: null,
                      scope: null,
                      has_refresh_token: false,
                    });
                    onNotify("Cleared cached OAuth 2.0 token.");
                  }}
                  className="rounded border border-[var(--border-subtle)] px-2 py-1 text-xs text-[var(--danger)] hover:bg-rose-500/10"
                >
                  Clear
                </button>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
