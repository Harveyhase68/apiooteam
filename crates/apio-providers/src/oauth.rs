//! Shared OAuth 2.0 Authorization Code + PKCE (S256) and automatic token refresh
//! for Cloud Storage Providers (Google Drive, Microsoft OneDrive, Dropbox) per ADR-006.
//!
//! All access tokens, refresh tokens, and optional client secrets live exclusively in
//! the OS Keyring (`SecretStore`) and are never persisted in SQLite or JSON exports.

use apio_domain::{SecretRef, SecretScope};
use apio_secrets::SecretStore;
use apio_sync::ProviderError;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudOAuthTokenBundle {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub token_url: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CloudOAuthProfile {
    pub provider_label: &'static str,
    pub auth_url: String,
    pub token_url: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub scopes: Vec<String>,
    pub extra_auth_params: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudOAuthStatus {
    pub has_token: bool,
    pub has_refresh_token: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub is_expired: bool,
}

/// Manages an OAuth 2.0 bearer token in memory with automatic refresh & OS Keyring writeback.
/// Also accepts raw pasted access tokens for headless/testing scenarios.
pub struct CloudTokenSource {
    client: Client,
    secret_key: Option<String>,
    secrets: Option<Arc<dyn SecretStore>>,
    bundle: Mutex<CloudOAuthTokenBundle>,
}

impl CloudTokenSource {
    /// Creates a token source from a raw secret string (either JSON `CloudOAuthTokenBundle`
    /// or a plain bearer access token) plus optional `SecretStore` for persisting refreshed tokens.
    pub fn from_raw_secret(
        raw_secret: &str,
        secret_key: Option<String>,
        secrets: Option<Arc<dyn SecretStore>>,
    ) -> Self {
        let bundle = serde_json::from_str::<CloudOAuthTokenBundle>(raw_secret).unwrap_or_else(|_| {
            CloudOAuthTokenBundle {
                access_token: raw_secret.trim().to_string(),
                refresh_token: None,
                expires_at: None,
                token_url: None,
                client_id: None,
                client_secret: None,
                scope: None,
            }
        });
        Self {
            client: Client::builder()
                .user_agent("ApiOTeam/0.1")
                .build()
                .unwrap_or_else(|_| Client::new()),
            secret_key,
            secrets,
            bundle: Mutex::new(bundle),
        }
    }

    pub fn from_static_token(token: impl Into<String>) -> Self {
        Self::from_raw_secret(&token.into(), None, None)
    }

    /// Returns a valid access token, proactively refreshing if within 60s of expiry.
    pub async fn get_valid_token(&self) -> Result<String, ProviderError> {
        let mut guard = self.bundle.lock().await;
        let needs_refresh = guard
            .expires_at
            .map(|exp| Utc::now() + Duration::seconds(60) >= exp)
            .unwrap_or(false);

        if needs_refresh && guard.refresh_token.is_some() {
            self.refresh_locked(&mut guard).await?;
        }
        if guard.access_token.is_empty() {
            return Err(ProviderError::AuthFailed(
                "No OAuth access token configured. Connect via OAuth 2.0 PKCE or paste an access token.".to_string(),
            ));
        }
        Ok(guard.access_token.clone())
    }

    /// Forces a token refresh after an HTTP 401 response if a refresh_token is available.
    pub async fn force_refresh(&self) -> Result<Option<String>, ProviderError> {
        let mut guard = self.bundle.lock().await;
        if guard.refresh_token.is_none() || guard.token_url.is_none() {
            return Ok(None);
        }
        self.refresh_locked(&mut guard).await?;
        Ok(Some(guard.access_token.clone()))
    }

    async fn refresh_locked(
        &self,
        bundle: &mut CloudOAuthTokenBundle,
    ) -> Result<(), ProviderError> {
        let refresh_token = bundle
            .refresh_token
            .clone()
            .ok_or_else(|| ProviderError::AuthFailed("missing OAuth refresh_token".to_string()))?;
        let token_url = bundle
            .token_url
            .clone()
            .ok_or_else(|| ProviderError::AuthFailed("missing OAuth token_url".to_string()))?;
        let client_id = bundle
            .client_id
            .clone()
            .ok_or_else(|| ProviderError::AuthFailed("missing OAuth client_id".to_string()))?;

        let mut form: Vec<(&str, String)> = vec![
            ("grant_type", "refresh_token".to_string()),
            ("refresh_token", refresh_token),
            ("client_id", client_id),
        ];
        if let Some(ref cs) = bundle.client_secret {
            if !cs.is_empty() {
                form.push(("client_secret", cs.clone()));
            }
        }

        let resp = self
            .client
            .post(&token_url)
            .form(&form)
            .send()
            .await
            .map_err(|e| ProviderError::Network(format!("OAuth refresh failed: {e}")))?;

        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(format!("invalid OAuth refresh response: {e}")))?;
        if !status.is_success() {
            let err = body
                .get("error_description")
                .or_else(|| body.get("error"))
                .and_then(|v| v.as_str())
                .unwrap_or("token refresh rejected");
            return Err(ProviderError::AuthFailed(format!(
                "OAuth token refresh failed ({status}): {err}"
            )));
        }

        let new_access = body
            .get("access_token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::AuthFailed("refresh response missing access_token".into()))?;
        bundle.access_token = new_access.to_string();
        if let Some(new_refresh) = body.get("refresh_token").and_then(|v| v.as_str()) {
            bundle.refresh_token = Some(new_refresh.to_string());
        }
        if let Some(expires_in) = body.get("expires_in").and_then(|v| v.as_i64()) {
            bundle.expires_at = Some(Utc::now() + Duration::seconds(expires_in));
        }

        // Persist updated bundle back into OS Keyring transparently
        if let (Some(secrets), Some(key)) = (&self.secrets, &self.secret_key) {
            if let Ok(serialized) = serde_json::to_string(bundle) {
                let sref = SecretRef::new(SecretScope::StorageProvider, key.clone());
                let _ = secrets.set(&sref, SecretString::new(serialized.into_boxed_str()));
            }
        }
        Ok(())
    }
}

/// Executes an interactive OAuth 2.0 Authorization Code + PKCE (S256) flow using a
/// temporary loopback `http://127.0.0.1:<port>/callback` listener (RFC 8252).
///
/// Opens the system browser to the provider's consent screen, waits up to 180 seconds
/// for the loopback callback, verifies CSRF `state`, exchanges the authorization code
/// for access + refresh tokens, and stores the bundle securely in `secrets`.
pub async fn run_oauth2_pkce_flow(
    profile: CloudOAuthProfile,
    secret_key: &str,
    secrets: &dyn SecretStore,
) -> Result<CloudOAuthStatus, ProviderError> {
    if profile.client_id.trim().is_empty() {
        return Err(ProviderError::AuthFailed(format!(
            "OAuth Client ID is required for {} (configure your BYO OAuth App Client ID first).",
            profile.provider_label
        )));
    }

    // 1. Bind ephemeral loopback port on 127.0.0.1
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| ProviderError::Network(format!("failed binding OAuth loopback port: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| ProviderError::Network(e.to_string()))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    // 2. Generate PKCE S256 verifier/challenge + CSRF state
    let mut verifier_raw = [0u8; 32];
    let mut state_raw = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut verifier_raw);
    rand::thread_rng().fill_bytes(&mut state_raw);
    let code_verifier = URL_SAFE_NO_PAD.encode(verifier_raw);
    let code_challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(code_verifier.as_bytes()));
    let state_token = URL_SAFE_NO_PAD.encode(state_raw);

    // 3. Build authorization URL
    let mut auth_url = url::Url::parse(&profile.auth_url)
        .map_err(|e| ProviderError::InvalidPath {
            path: profile.auth_url.clone(),
            reason: e.to_string(),
        })?;
    {
        let mut qp = auth_url.query_pairs_mut();
        qp.append_pair("response_type", "code");
        qp.append_pair("client_id", profile.client_id.trim());
        qp.append_pair("redirect_uri", &redirect_uri);
        qp.append_pair("code_challenge", &code_challenge);
        qp.append_pair("code_challenge_method", "S256");
        qp.append_pair("state", &state_token);
        if !profile.scopes.is_empty() {
            qp.append_pair("scope", &profile.scopes.join(" "));
        }
        for (k, v) in &profile.extra_auth_params {
            qp.append_pair(k, v);
        }
    }

    open_system_browser(auth_url.as_str())?;

    // 4. Wait for loopback callback (180s timeout)
    let (code, returned_state) = tokio::time::timeout(
        std::time::Duration::from_secs(180),
        accept_oauth_callback(&listener, profile.provider_label),
    )
    .await
    .map_err(|_| ProviderError::AuthFailed("OAuth 2.0 sign-in timed out after 180 seconds.".into()))??;

    if returned_state != state_token {
        return Err(ProviderError::AuthFailed(
            "OAuth state mismatch (possible CSRF); sign-in aborted.".to_string(),
        ));
    }

    // 5. Exchange code + code_verifier for tokens
    let client = Client::builder()
        .user_agent("ApiOTeam/0.1")
        .build()
        .map_err(|e| ProviderError::Network(e.to_string()))?;

    let mut form: Vec<(&str, String)> = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("client_id", profile.client_id.trim().to_string()),
        ("code_verifier", code_verifier),
    ];
    if let Some(ref cs) = profile.client_secret {
        if !cs.trim().is_empty() {
            form.push(("client_secret", cs.trim().to_string()));
        }
    }

    let resp = client
        .post(&profile.token_url)
        .form(&form)
        .send()
        .await
        .map_err(|e| ProviderError::Network(format!("OAuth token exchange failed: {e}")))?;
    let status = resp.status();
    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| ProviderError::Network(format!("invalid OAuth token response: {e}")))?;
    if !status.is_success() {
        let msg = body
            .get("error_description")
            .or_else(|| body.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("token exchange rejected");
        return Err(ProviderError::AuthFailed(format!(
            "OAuth token exchange failed ({status}): {msg}"
        )));
    }

    let access_token = body
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ProviderError::AuthFailed("OAuth response missing access_token".into()))?
        .to_string();
    let refresh_token = body
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let expires_at = body
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .map(|s| Utc::now() + Duration::seconds(s));
    let scope = body
        .get("scope")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);

    let bundle = CloudOAuthTokenBundle {
        access_token,
        refresh_token: refresh_token.clone(),
        expires_at,
        token_url: Some(profile.token_url),
        client_id: Some(profile.client_id.trim().to_string()),
        client_secret: profile.client_secret.filter(|s| !s.trim().is_empty()),
        scope,
    };

    let serialized = serde_json::to_string(&bundle)
        .map_err(|e| ProviderError::Io(e.to_string()))?;
    let sref = SecretRef::new(SecretScope::StorageProvider, secret_key.to_string());
    secrets
        .set(&sref, SecretString::new(serialized.into_boxed_str()))
        .map_err(|e| ProviderError::AuthFailed(format!("failed saving token to OS Keyring: {e}")))?;

    Ok(CloudOAuthStatus {
        has_token: true,
        has_refresh_token: refresh_token.is_some(),
        expires_at,
        is_expired: false,
    })
}

pub fn inspect_oauth_token_status(
    secret_key: &str,
    secrets: &dyn SecretStore,
) -> Result<CloudOAuthStatus, ProviderError> {
    let sref = SecretRef::new(SecretScope::StorageProvider, secret_key.to_string());
    let Some(raw) = secrets
        .get(&sref)
        .map_err(|e| ProviderError::AuthFailed(e.to_string()))?
    else {
        return Ok(CloudOAuthStatus {
            has_token: false,
            has_refresh_token: false,
            expires_at: None,
            is_expired: false,
        });
    };
    let text = raw.expose_secret();
    if let Ok(bundle) = serde_json::from_str::<CloudOAuthTokenBundle>(text) {
        let is_expired = bundle
            .expires_at
            .map(|e| Utc::now() >= e)
            .unwrap_or(false);
        Ok(CloudOAuthStatus {
            has_token: !bundle.access_token.is_empty(),
            has_refresh_token: bundle.refresh_token.is_some(),
            expires_at: bundle.expires_at,
            is_expired,
        })
    } else {
        Ok(CloudOAuthStatus {
            has_token: !text.trim().is_empty(),
            has_refresh_token: false,
            expires_at: None,
            is_expired: false,
        })
    }
}

async fn accept_oauth_callback(
    listener: &TcpListener,
    provider_label: &str,
) -> Result<(String, String), ProviderError> {
    let (mut stream, _) = listener
        .accept()
        .await
        .map_err(|e| ProviderError::Network(e.to_string()))?;

    let mut buf = [0u8; 8192];
    let n = stream
        .read(&mut buf)
        .await
        .map_err(|e| ProviderError::Network(e.to_string()))?;
    let req_str = String::from_utf8_lossy(&buf[..n]);
    let first_line = req_str.lines().next().unwrap_or_default();
    let path_and_query = first_line.split_whitespace().nth(1).unwrap_or("/");
    let dummy_url = url::Url::parse(&format!("http://127.0.0.1{path_and_query}"))
        .map_err(|e| ProviderError::AuthFailed(format!("malformed OAuth callback: {e}")))?;

    let params: HashMap<String, String> = dummy_url.query_pairs().into_owned().collect();

    if let Some(err) = params.get("error") {
        let desc = params
            .get("error_description")
            .cloned()
            .unwrap_or_else(|| err.clone());
        let html = format!(
            "<html><body style='font-family:sans-serif;padding:2rem'><h2>ApiOTeam — {provider_label} Sign-In Failed</h2><p>{desc}</p><p>You may close this tab.</p></body></html>"
        );
        let resp = format!(
            "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        return Err(ProviderError::AuthFailed(format!(
            "{provider_label} OAuth denied: {desc}"
        )));
    }

    let code = params
        .get("code")
        .cloned()
        .ok_or_else(|| ProviderError::AuthFailed("OAuth callback missing code parameter".into()))?;
    let state = params
        .get("state")
        .cloned()
        .ok_or_else(|| ProviderError::AuthFailed("OAuth callback missing state parameter".into()))?;

    let html = format!(
        "<html><body style='font-family:sans-serif;padding:2rem'><h2>ApiOTeam Connected to {provider_label}</h2><p>Authentication succeeded. You can close this browser tab and return to ApiOTeam.</p></body></html>"
    );
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        html.len(),
        html
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    Ok((code, state))
}

fn open_system_browser(url: &str) -> Result<(), ProviderError> {
    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();

    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open").arg(url).spawn();

    #[cfg(all(unix, not(target_os = "macos")))]
    let status = std::process::Command::new("xdg-open").arg(url).spawn();

    status
        .map(|_| ())
        .map_err(|e| ProviderError::Io(format!("failed launching browser for OAuth2 sign-in: {e}")))
}
