use crate::error::HttpEngineError;
use apio_domain::{
    ApiKeyPlacement, AuthConfig, JwtAlgorithm, JwtPlacement, OAuth1SignatureMethod,
    OAuth2GrantType, PkceMethod, SecretRef,
};
use apio_secrets::SecretStore;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as BASE64_STD, URL_SAFE_NO_PAD as BASE64_URL};
use chrono::{DateTime, Duration, Utc};
use hmac::{Hmac, Mac};
use jsonwebtoken::{Algorithm, EncodingKey, Header as JwtHeader};
use rand::RngCore;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuth2TokenBundle {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub token_type: Option<String>,
    pub scope: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
}

impl OAuth2TokenBundle {
    pub fn is_expired_soon(&self) -> bool {
        match self.expires_at {
            Some(exp) => exp <= Utc::now() + Duration::seconds(30),
            None => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuth2AuthCodeStart {
    pub authorize_url: String,
    pub redirect_uri: String,
}

#[derive(Debug, Default)]
pub struct AppliedAuth {
    pub headers: Vec<(String, String)>,
    pub query_params: Vec<(String, String)>,
    pub secret_values_to_redact: Vec<String>,
}

/// Applies the effective `AuthConfig` onto outbound headers/query params and records all resolved
/// secrets so `SecretRedactor` strips them from logs and saved request snapshots.
pub async fn apply_auth<R>(
    auth: &AuthConfig,
    collection_default_auth: Option<&AuthConfig>,
    method: &str,
    target_url: &Url,
    secrets: &dyn SecretStore,
    http_client: &reqwest::Client,
    mut resolve_vars: R,
) -> Result<AppliedAuth, HttpEngineError>
where
    R: FnMut(&str) -> String,
{
    let effective = match auth {
        AuthConfig::InheritFromCollection => collection_default_auth.unwrap_or(&AuthConfig::None),
        other => other,
    };

    let mut applied = AppliedAuth::default();

    match effective {
        AuthConfig::None | AuthConfig::InheritFromCollection => {}

        AuthConfig::ApiKey {
            key_name,
            placement,
            value_ref,
        } => {
            let key_resolved = resolve_vars(key_name);
            let raw_val = read_secret_or_empty(secrets, value_ref)?;
            let val_resolved = resolve_vars(&raw_val);
            if !val_resolved.is_empty() {
                applied.secret_values_to_redact.push(val_resolved.clone());
            }
            match placement {
                ApiKeyPlacement::Header => {
                    applied.headers.push((key_resolved, val_resolved));
                }
                ApiKeyPlacement::Query => {
                    applied.query_params.push((key_resolved, val_resolved));
                }
            }
        }

        AuthConfig::Basic {
            username,
            password_ref,
        } => {
            let user = resolve_vars(username);
            let pass_raw = read_secret_or_empty(secrets, password_ref)?;
            let pass = resolve_vars(&pass_raw);
            if !pass.is_empty() {
                applied.secret_values_to_redact.push(pass.clone());
            }
            let encoded = BASE64_STD.encode(format!("{user}:{pass}"));
            applied.secret_values_to_redact.push(encoded.clone());
            applied
                .headers
                .push(("Authorization".to_string(), format!("Basic {encoded}")));
        }

        AuthConfig::Bearer { token_ref, prefix } => {
            let token_raw = read_secret_or_empty(secrets, token_ref)?;
            let token = resolve_vars(&token_raw);
            if !token.is_empty() {
                applied.secret_values_to_redact.push(token.clone());
            }
            let pfx = prefix
                .as_deref()
                .map(&mut resolve_vars)
                .filter(|p| !p.trim().is_empty())
                .unwrap_or_else(|| "Bearer".to_string());
            applied
                .headers
                .push(("Authorization".to_string(), format!("{pfx} {token}")));
        }

        AuthConfig::JwtBearer {
            algorithm,
            payload_json,
            headers_json,
            secret_or_private_key_ref,
            secret_is_base64,
            add_to,
            header_prefix,
        } => {
            let secret_raw = read_secret_or_empty(secrets, secret_or_private_key_ref)?;
            let secret_resolved = resolve_vars(&secret_raw);
            if secret_resolved.is_empty() {
                return Err(HttpEngineError::Auth(
                    "JWT signing secret / private key is empty.".to_string(),
                ));
            }
            applied.secret_values_to_redact.push(secret_resolved.clone());

            let payload_resolved = resolve_vars(payload_json);
            let claims: serde_json::Value = serde_json::from_str(&payload_resolved)
                .map_err(|e| HttpEngineError::Auth(format!("invalid JWT payload JSON: {e}")))?;

            let alg = map_jwt_algorithm(*algorithm);
            let mut header = JwtHeader::new(alg);
            if let Some(h_raw) = headers_json {
                let h_resolved = resolve_vars(h_raw);
                if !h_resolved.trim().is_empty() {
                    let h_val: serde_json::Value = serde_json::from_str(&h_resolved).map_err(|e| {
                        HttpEngineError::Auth(format!("invalid JWT header JSON: {e}"))
                    })?;
                    if let Some(kid) = h_val.get("kid").and_then(|v| v.as_str()) {
                        header.kid = Some(kid.to_string());
                    }
                    if let Some(typ) = h_val.get("typ").and_then(|v| v.as_str()) {
                        header.typ = Some(typ.to_string());
                    }
                }
            }

            let encoding_key = build_jwt_encoding_key(*algorithm, &secret_resolved, *secret_is_base64)?;
            let jwt = jsonwebtoken::encode(&header, &claims, &encoding_key)
                .map_err(|e| HttpEngineError::Auth(format!("JWT signing failed: {e}")))?;

            applied.secret_values_to_redact.push(jwt.clone());
            match add_to {
                JwtPlacement::Header => {
                    let pfx = resolve_vars(header_prefix);
                    let value = if pfx.trim().is_empty() {
                        jwt
                    } else {
                        format!("{} {jwt}", pfx.trim())
                    };
                    applied.headers.push(("Authorization".to_string(), value));
                }
                JwtPlacement::Query => {
                    applied.query_params.push(("token".to_string(), jwt));
                }
            }
        }

        AuthConfig::OAuth1 {
            signature_method,
            consumer_key,
            consumer_secret_ref,
            access_token,
            token_secret_ref,
            callback_url,
            realm,
            add_params_to_header,
        } => {
            let ck = resolve_vars(consumer_key);
            let cs = resolve_vars(&read_secret_or_empty(secrets, consumer_secret_ref)?);
            let token = access_token.as_deref().map(&mut resolve_vars).unwrap_or_default();
            let ts = match token_secret_ref {
                Some(r) => resolve_vars(&read_secret_or_empty(secrets, r)?),
                None => String::new(),
            };
            if !cs.is_empty() {
                applied.secret_values_to_redact.push(cs.clone());
            }
            if !ts.is_empty() {
                applied.secret_values_to_redact.push(ts.clone());
            }

            let nonce = random_urlsafe_string(16);
            let timestamp = Utc::now().timestamp().to_string();
            let sig_method_str = match signature_method {
                OAuth1SignatureMethod::HmacSha1 => "HMAC-SHA1",
                OAuth1SignatureMethod::HmacSha256 => "HMAC-SHA256",
                OAuth1SignatureMethod::Plaintext => "PLAINTEXT",
            };

            let mut oauth_params: BTreeMap<String, String> = BTreeMap::new();
            oauth_params.insert("oauth_consumer_key".into(), ck);
            oauth_params.insert("oauth_nonce".into(), nonce);
            oauth_params.insert("oauth_signature_method".into(), sig_method_str.into());
            oauth_params.insert("oauth_timestamp".into(), timestamp);
            oauth_params.insert("oauth_version".into(), "1.0".into());
            if !token.is_empty() {
                oauth_params.insert("oauth_token".into(), token);
            }
            if let Some(cb) = callback_url {
                let cb_resolved = resolve_vars(cb);
                if !cb_resolved.is_empty() {
                    oauth_params.insert("oauth_callback".into(), cb_resolved);
                }
            }

            let signature = sign_oauth1(
                *signature_method,
                method,
                target_url,
                &oauth_params,
                &cs,
                &ts,
            )?;
            oauth_params.insert("oauth_signature".into(), signature);

            if *add_params_to_header {
                let mut parts: Vec<String> = Vec::new();
                if let Some(r) = realm {
                    let r_res = resolve_vars(r);
                    if !r_res.is_empty() {
                        parts.push(format!("realm=\"{}\"", r_res.replace('"', "\\\"")));
                    }
                }
                for (k, v) in &oauth_params {
                    parts.push(format!("{}=\"{}\"", oauth_encode(k), oauth_encode(v)));
                }
                applied.headers.push((
                    "Authorization".to_string(),
                    format!("OAuth {}", parts.join(", ")),
                ));
            } else {
                for (k, v) in oauth_params {
                    applied.query_params.push((k, v));
                }
            }
        }

        AuthConfig::OAuth2 {
            grant_type,
            token_url,
            client_id,
            client_secret_ref,
            scopes,
            audience,
            token_cache_ref,
            header_prefix,
            ..
        } => {
            let resolved_token_url = resolve_vars(token_url);
            let resolved_client_id = resolve_vars(client_id);
            let resolved_client_secret = match client_secret_ref {
                Some(r) => {
                    let s = resolve_vars(&read_secret_or_empty(secrets, r)?);
                    if s.is_empty() { None } else { Some(s) }
                }
                None => None,
            };
            if let Some(ref cs) = resolved_client_secret {
                applied.secret_values_to_redact.push(cs.clone());
            }

            let cached = load_oauth2_bundle(secrets, token_cache_ref)?;
            let bundle = match cached {
                Some(b) if !b.is_expired_soon() => b,
                Some(ref b) if b.refresh_token.is_some() => {
                    let rt = b.refresh_token.as_deref().unwrap_or_default();
                    let refreshed = refresh_oauth2_token(
                        http_client,
                        &resolved_token_url,
                        &resolved_client_id,
                        resolved_client_secret.as_deref(),
                        rt,
                        scopes,
                    )
                    .await?;
                    store_oauth2_bundle(secrets, token_cache_ref, &refreshed)?;
                    refreshed
                }
                _ if *grant_type == OAuth2GrantType::ClientCredentials => {
                    let fetched = fetch_client_credentials_token(
                        http_client,
                        &resolved_token_url,
                        &resolved_client_id,
                        resolved_client_secret.as_deref(),
                        scopes,
                        audience.as_deref(),
                    )
                    .await?;
                    store_oauth2_bundle(secrets, token_cache_ref, &fetched)?;
                    fetched
                }
                _ => {
                    return Err(HttpEngineError::Auth(
                        "No valid OAuth 2.0 access token cached. Click 'Get New Access Token' in the Auth tab first."
                            .to_string(),
                    ));
                }
            };

            applied
                .secret_values_to_redact
                .push(bundle.access_token.clone());
            if let Some(ref rt) = bundle.refresh_token {
                applied.secret_values_to_redact.push(rt.clone());
            }
            let pfx = if header_prefix.trim().is_empty() {
                "Bearer"
            } else {
                header_prefix.trim()
            };
            applied.headers.push((
                "Authorization".to_string(),
                format!("{pfx} {}", bundle.access_token),
            ));
        }
    }

    Ok(applied)
}

/// Fetches an OAuth 2.0 token using the Client Credentials grant and returns the bundle.
pub async fn fetch_client_credentials_token(
    client: &reqwest::Client,
    token_url: &str,
    client_id: &str,
    client_secret: Option<&str>,
    scopes: &[String],
    audience: Option<&str>,
) -> Result<OAuth2TokenBundle, HttpEngineError> {
    let mut form: Vec<(&str, String)> = vec![
        ("grant_type", "client_credentials".to_string()),
        ("client_id", client_id.to_string()),
    ];
    if let Some(secret) = client_secret
        && !secret.is_empty() {
            form.push(("client_secret", secret.to_string()));
        }
    let scope_str = scopes
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if !scope_str.is_empty() {
        form.push(("scope", scope_str));
    }
    if let Some(aud) = audience
        && !aud.trim().is_empty() {
            form.push(("audience", aud.trim().to_string()));
        }

    exchange_token_endpoint(client, token_url, &form).await
}

/// Exchanges a refresh_token for a fresh OAuth 2.0 access token.
pub async fn refresh_oauth2_token(
    client: &reqwest::Client,
    token_url: &str,
    client_id: &str,
    client_secret: Option<&str>,
    refresh_token: &str,
    scopes: &[String],
) -> Result<OAuth2TokenBundle, HttpEngineError> {
    let mut form: Vec<(&str, String)> = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh_token.to_string()),
        ("client_id", client_id.to_string()),
    ];
    if let Some(secret) = client_secret
        && !secret.is_empty() {
            form.push(("client_secret", secret.to_string()));
        }
    let scope_str = scopes.join(" ");
    if !scope_str.trim().is_empty() {
        form.push(("scope", scope_str));
    }

    let mut bundle = exchange_token_endpoint(client, token_url, &form).await?;
    if bundle.refresh_token.is_none() {
        bundle.refresh_token = Some(refresh_token.to_string());
    }
    Ok(bundle)
}

/// Executes an OAuth 2.0 Authorization Code (+ PKCE) flow using a safe local loopback server
/// (`http://127.0.0.1:<ephemeral>/oauth/callback`) with cryptographic `state` validation.
///
/// Calls `on_authorize_url(url)` so the desktop shell can open the user's default system browser.
#[allow(clippy::too_many_arguments)]
pub async fn run_oauth2_pkce_flow<F>(
    client: &reqwest::Client,
    auth_url: &str,
    token_url: &str,
    client_id: &str,
    client_secret: Option<&str>,
    scopes: &[String],
    use_pkce: bool,
    pkce_method: PkceMethod,
    audience: Option<&str>,
    on_authorize_url: F,
) -> Result<OAuth2TokenBundle, HttpEngineError>
where
    F: FnOnce(&str) -> Result<(), String>,
{
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/oauth/callback");

    let state = random_urlsafe_string(24);
    let code_verifier = random_urlsafe_string(48);
    let code_challenge = match pkce_method {
        PkceMethod::S256 => {
            let digest = Sha256::digest(code_verifier.as_bytes());
            BASE64_URL.encode(digest)
        }
        PkceMethod::Plain => code_verifier.clone(),
    };

    let mut url =
        Url::parse(auth_url).map_err(|e| HttpEngineError::Auth(format!("invalid auth_url: {e}")))?;
    {
        let mut qp = url.query_pairs_mut();
        qp.append_pair("response_type", "code");
        qp.append_pair("client_id", client_id);
        qp.append_pair("redirect_uri", &redirect_uri);
        qp.append_pair("state", &state);
        let scope_str = scopes.join(" ");
        if !scope_str.trim().is_empty() {
            qp.append_pair("scope", &scope_str);
        }
        if use_pkce {
            qp.append_pair("code_challenge", &code_challenge);
            qp.append_pair(
                "code_challenge_method",
                match pkce_method {
                    PkceMethod::S256 => "S256",
                    PkceMethod::Plain => "plain",
                },
            );
        }
        if let Some(aud) = audience
            && !aud.trim().is_empty() {
                qp.append_pair("audience", aud.trim());
            }
    }

    on_authorize_url(url.as_str()).map_err(HttpEngineError::Auth)?;

    // Wait up to 3 minutes for the loopback OAuth callback
    let accept_res = tokio::time::timeout(std::time::Duration::from_secs(180), listener.accept())
        .await
        .map_err(|_| HttpEngineError::Auth("OAuth 2.0 callback timed out after 3 minutes.".into()))?
        .map_err(HttpEngineError::Io)?;

    let (mut stream, _) = accept_res;
    let mut buf = vec![0u8; 8192];
    let n = stream.read(&mut buf).await?;
    let request_line = String::from_utf8_lossy(&buf[..n])
        .lines()
        .next()
        .unwrap_or("")
        .to_string();

    let path_and_query = request_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| HttpEngineError::Auth("Malformed OAuth callback request.".into()))?;

    let parsed_cb = Url::parse(&format!("http://127.0.0.1{path_and_query}"))
        .map_err(|e| HttpEngineError::Auth(format!("Invalid callback URL: {e}")))?;

    let mut received_code = None;
    let mut received_state = None;
    let mut received_error = None;
    for (k, v) in parsed_cb.query_pairs() {
        match k.as_ref() {
            "code" => received_code = Some(v.into_owned()),
            "state" => received_state = Some(v.into_owned()),
            "error" => received_error = Some(v.into_owned()),
            _ => {}
        }
    }

    let html_body = if received_error.is_none()
        && received_state.as_deref() == Some(state.as_str())
        && received_code.is_some()
    {
        "<html><body style='font-family:sans-serif;padding:32px'><h2>ApiOTeam Authorization Complete</h2><p>You can safely close this browser tab and return to ApiOTeam.</p></body></html>"
    } else {
        "<html><body style='font-family:sans-serif;padding:32px'><h2>Authorization Failed</h2><p>Please check ApiOTeam for details.</p></body></html>"
    };

    let http_reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        html_body.len(),
        html_body
    );
    let _ = stream.write_all(http_reply.as_bytes()).await;
    let _ = stream.shutdown().await;

    if let Some(err) = received_error {
        return Err(HttpEngineError::Auth(format!(
            "OAuth provider returned error: {err}"
        )));
    }
    if received_state.as_deref() != Some(state.as_str()) {
        return Err(HttpEngineError::Auth(
            "OAuth 2.0 state mismatch — aborted to prevent CSRF.".to_string(),
        ));
    }
    let code = received_code
        .ok_or_else(|| HttpEngineError::Auth("OAuth callback missing 'code' parameter.".into()))?;

    let mut form: Vec<(&str, String)> = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("client_id", client_id.to_string()),
    ];
    if let Some(secret) = client_secret
        && !secret.is_empty() {
            form.push(("client_secret", secret.to_string()));
        }
    if use_pkce {
        form.push(("code_verifier", code_verifier));
    }

    exchange_token_endpoint(client, token_url, &form).await
}

pub fn load_oauth2_bundle(
    secrets: &dyn SecretStore,
    cache_ref: &SecretRef,
) -> Result<Option<OAuth2TokenBundle>, HttpEngineError> {
    let Some(secret) = secrets.get(cache_ref)? else {
        return Ok(None);
    };
    let parsed: OAuth2TokenBundle = serde_json::from_str(secret.expose_secret())
        .map_err(|e| HttpEngineError::Auth(format!("corrupt cached OAuth2 token bundle: {e}")))?;
    Ok(Some(parsed))
}

pub fn store_oauth2_bundle(
    secrets: &dyn SecretStore,
    cache_ref: &SecretRef,
    bundle: &OAuth2TokenBundle,
) -> Result<(), HttpEngineError> {
    let json = serde_json::to_string(bundle)
        .map_err(|e| HttpEngineError::Auth(format!("failed to serialize OAuth2 token: {e}")))?;
    secrets.set(cache_ref, SecretString::from(json))?;
    Ok(())
}

async fn exchange_token_endpoint(
    client: &reqwest::Client,
    token_url: &str,
    form: &[(&str, String)],
) -> Result<OAuth2TokenBundle, HttpEngineError> {
    let resp = client
        .post(token_url)
        .header("Accept", "application/json")
        .form(form)
        .send()
        .await
        .map_err(|e| HttpEngineError::Auth(format!("token endpoint request failed: {e}")))?;

    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|e| HttpEngineError::Auth(format!("failed reading token response: {e}")))?;

    if !status.is_success() {
        return Err(HttpEngineError::Auth(format!(
            "token endpoint returned HTTP {}: {}",
            status.as_u16(),
            body_text.chars().take(240).collect::<String>()
        )));
    }

    let val: serde_json::Value = serde_json::from_str(&body_text)
        .map_err(|e| HttpEngineError::Auth(format!("token endpoint returned non-JSON: {e}")))?;

    let access_token = val
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| HttpEngineError::Auth("token response missing 'access_token'".into()))?
        .to_string();

    let refresh_token = val
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let token_type = val
        .get("token_type")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let scope = val
        .get("scope")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let expires_at = val
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .map(|secs| Utc::now() + Duration::seconds(secs));

    Ok(OAuth2TokenBundle {
        access_token,
        refresh_token,
        token_type,
        scope,
        expires_at,
    })
}

fn read_secret_or_empty(
    secrets: &dyn SecretStore,
    secret_ref: &SecretRef,
) -> Result<String, HttpEngineError> {
    Ok(secrets
        .get(secret_ref)?
        .map(|s| s.expose_secret().to_string())
        .unwrap_or_default())
}

fn map_jwt_algorithm(alg: JwtAlgorithm) -> Algorithm {
    match alg {
        JwtAlgorithm::Hs256 => Algorithm::HS256,
        JwtAlgorithm::Hs384 => Algorithm::HS384,
        JwtAlgorithm::Hs512 => Algorithm::HS512,
        JwtAlgorithm::Rs256 => Algorithm::RS256,
        JwtAlgorithm::Rs384 => Algorithm::RS384,
        JwtAlgorithm::Rs512 => Algorithm::RS512,
        JwtAlgorithm::Es256 => Algorithm::ES256,
        JwtAlgorithm::Es384 => Algorithm::ES384,
    }
}

fn build_jwt_encoding_key(
    alg: JwtAlgorithm,
    secret_or_pem: &str,
    is_base64: bool,
) -> Result<EncodingKey, HttpEngineError> {
    match alg {
        JwtAlgorithm::Hs256 | JwtAlgorithm::Hs384 | JwtAlgorithm::Hs512 => {
            if is_base64 {
                EncodingKey::from_base64_secret(secret_or_pem)
                    .map_err(|e| HttpEngineError::Auth(format!("invalid Base64 JWT secret: {e}")))
            } else {
                Ok(EncodingKey::from_secret(secret_or_pem.as_bytes()))
            }
        }
        JwtAlgorithm::Rs256 | JwtAlgorithm::Rs384 | JwtAlgorithm::Rs512 => {
            EncodingKey::from_rsa_pem(secret_or_pem.as_bytes())
                .map_err(|e| HttpEngineError::Auth(format!("invalid RSA PEM private key: {e}")))
        }
        JwtAlgorithm::Es256 | JwtAlgorithm::Es384 => {
            EncodingKey::from_ec_pem(secret_or_pem.as_bytes())
                .map_err(|e| HttpEngineError::Auth(format!("invalid EC PEM private key: {e}")))
        }
    }
}

/// RFC 5849 percent-encoding (unreserved characters ALPHA / DIGIT / '-' / '.' / '_' / '~').
pub(crate) fn oauth_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(*byte as char);
            }
            _ => {
                out.push_str(&format!("%{:02X}", byte));
            }
        }
    }
    out
}

fn sign_oauth1(
    method_kind: OAuth1SignatureMethod,
    http_method: &str,
    url: &Url,
    oauth_params: &BTreeMap<String, String>,
    consumer_secret: &str,
    token_secret: &str,
) -> Result<String, HttpEngineError> {
    let signing_key = format!(
        "{}&{}",
        oauth_encode(consumer_secret),
        oauth_encode(token_secret)
    );

    if method_kind == OAuth1SignatureMethod::Plaintext {
        return Ok(signing_key);
    }

    let mut all_params: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (oauth_encode(&k), oauth_encode(&v)))
        .collect();
    for (k, v) in oauth_params {
        all_params.push((oauth_encode(k), oauth_encode(v)));
    }
    all_params.sort();

    let param_str = all_params
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");

    let mut base_url = url.clone();
    base_url.set_query(None);
    base_url.set_fragment(None);

    let base_string = format!(
        "{}&{}&{}",
        http_method.to_ascii_uppercase(),
        oauth_encode(base_url.as_str()),
        oauth_encode(&param_str)
    );

    match method_kind {
        OAuth1SignatureMethod::HmacSha1 => {
            type HmacSha1 = Hmac<Sha1>;
            let mut mac = HmacSha1::new_from_slice(signing_key.as_bytes())
                .map_err(|e| HttpEngineError::Auth(e.to_string()))?;
            mac.update(base_string.as_bytes());
            Ok(BASE64_STD.encode(mac.finalize().into_bytes()))
        }
        OAuth1SignatureMethod::HmacSha256 => {
            type HmacSha256 = Hmac<Sha256>;
            let mut mac = HmacSha256::new_from_slice(signing_key.as_bytes())
                .map_err(|e| HttpEngineError::Auth(e.to_string()))?;
            mac.update(base_string.as_bytes());
            Ok(BASE64_STD.encode(mac.finalize().into_bytes()))
        }
        OAuth1SignatureMethod::Plaintext => unreachable!(),
    }
}

fn random_urlsafe_string(num_bytes: usize) -> String {
    let mut bytes = vec![0u8; num_bytes];
    rand::thread_rng().fill_bytes(&mut bytes);
    BASE64_URL.encode(bytes)
}
