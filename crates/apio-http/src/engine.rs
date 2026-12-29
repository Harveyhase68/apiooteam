use crate::auth::apply_auth;
use crate::error::HttpEngineError;
use apio_domain::{
    ClientId, Collection, EntityMeta, HttpMethod, MultipartValue, Project, ProxyMode,
    ProxySettings, RawBodyFormat, Request, RequestBody, ResponseId, ResponseRecord,
    ResponseTiming, TlsSettings, resolve_template,
};
use apio_secrets::{SecretRedactor, SecretStore};
use apio_storage_sqlite::SqliteDatabase;
use chrono::Utc;
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Cursor;
use std::str::FromStr;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_util::sync::CancellationToken;
use url::Url;

const MAX_INLINE_PREVIEW_BYTES: usize = 512 * 1024; // 512 KiB preview; larger bodies stream via apio-blob://

pub struct ExecutionContext<'a> {
    pub request: &'a Request,
    pub project: &'a Project,
    pub collection: &'a Collection,
    pub db: &'a SqliteDatabase,
    pub secrets: &'a dyn SecretStore,
    pub client_id: ClientId,
    pub cancel_token: CancellationToken,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionOutput {
    pub response: ResponseRecord,
    /// Optional UTF-8 preview (truncated at 512 KiB for safety; full body lives in SQLite `blob_chunks`).
    pub preview_text: Option<String>,
    pub preview_truncated: bool,
    pub unresolved_variables: Vec<String>,
}

/// Executes an HTTP request asynchronously without mutating the stored `Request` definition:
/// 1. Resolves `{{variable_name}}` (`Collection` overrides `Project`) and OS keyring secrets.
/// 2. Builds a TLS/proxy-configured `reqwest::Client` (or direct TCP tunnel for `CONNECT`).
/// 3. Streams response bytes into SQLite `blobs` + `blob_chunks` and persists a `ResponseRecord`.
/// 4. Redacts all resolved secrets before saving `request_snapshot_json`.
pub async fn execute_request(ctx: ExecutionContext<'_>) -> Result<ExecutionOutput, HttpEngineError> {
    let mut unresolved_set: HashSet<String> = HashSet::new();
    let mut secret_values: Vec<String> = Vec::new();

    let mut resolve_str = |input: &str| -> String {
        let res = resolve_template(
            input,
            &ctx.project.variables,
            &ctx.collection.variables,
            |sref| {
                ctx.secrets
                    .get(sref)
                    .ok()
                    .flatten()
                    .map(|s| s.expose_secret().to_string())
            },
        );
        for missing in res.unresolved {
            unresolved_set.insert(missing);
        }
        secret_values.extend(res.used_secret_values);
        res.rendered
    };

    // 1. Resolve HTTP method
    let method_str = ctx.request.method.as_str().trim().to_ascii_uppercase();
    let reqwest_method = reqwest::Method::from_bytes(method_str.as_bytes())
        .map_err(|e| HttpEngineError::InvalidMethod(method_str.clone(), e.to_string()))?;

    // 2. Resolve URL & query params
    let raw_url = resolve_str(&ctx.request.url).trim().to_string();
    if raw_url.is_empty() {
        return Err(HttpEngineError::InvalidUrl(
            raw_url,
            "URL cannot be empty".to_string(),
        ));
    }

    // Dedicated tunnel probe path when HTTP CONNECT is explicitly invoked
    if matches!(ctx.request.method, HttpMethod::Connect) {
        return execute_connect_probe(ctx, &raw_url, unresolved_set).await;
    }

    let url_with_scheme = if raw_url.contains("://") {
        raw_url.clone()
    } else {
        format!("https://{raw_url}")
    };

    let mut parsed_url = Url::parse(&url_with_scheme)
        .map_err(|e| HttpEngineError::InvalidUrl(url_with_scheme.clone(), e.to_string()))?;

    // Append enabled query parameters (respecting encode_url)
    let enabled_params: Vec<(String, String)> = ctx
        .request
        .query_params
        .iter()
        .filter(|p| p.enabled && !p.key.trim().is_empty())
        .map(|p| (resolve_str(&p.key), resolve_str(&p.value)))
        .collect();

    if !enabled_params.is_empty() {
        if ctx.request.settings.encode_url {
            let mut pairs = parsed_url.query_pairs_mut();
            for (k, v) in &enabled_params {
                pairs.append_pair(k, v);
            }
        } else {
            let raw_suffix = enabled_params
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&");
            let existing = parsed_url.query().unwrap_or("");
            let combined = if existing.is_empty() {
                raw_suffix
            } else {
                format!("{existing}&{raw_suffix}")
            };
            parsed_url.set_query(Some(&combined));
        }
    }

    // 3. Build configured HTTP client (cascaded Request -> Collection -> Project TLS/proxy/timeout)
    let effective_tls = ctx
        .request
        .settings
        .tls_override
        .as_ref()
        .or(ctx.collection.settings.tls_override.as_ref())
        .unwrap_or(&ctx.project.settings.tls);

    let effective_proxy = ctx
        .request
        .settings
        .proxy_override
        .as_ref()
        .unwrap_or(&ctx.project.settings.proxy);

    let timeout_ms = ctx
        .request
        .settings
        .timeout_ms
        .or(ctx.project.settings.default_timeout_ms)
        .unwrap_or(30_000);

    let follow_redirects = ctx
        .request
        .settings
        .follow_redirects
        .or(ctx.project.settings.follow_redirects)
        .unwrap_or(true);

    let max_redirects = ctx
        .request
        .settings
        .max_redirects
        .or(ctx.project.settings.max_redirects)
        .unwrap_or(10) as usize;

    let client = build_http_client(
        effective_tls,
        effective_proxy,
        timeout_ms,
        follow_redirects,
        max_redirects,
        ctx.secrets,
    )?;

    // 4. Apply Authentication (API Key, Basic, Bearer, JWT, OAuth1, OAuth2)
    let applied_auth = apply_auth(
        &ctx.request.auth,
        ctx.collection.settings.default_auth.as_ref(),
        &method_str,
        &parsed_url,
        ctx.secrets,
        &client,
        &mut resolve_str,
    )
    .await?;
    let auth_secrets = applied_auth.secret_values_to_redact;

    if !applied_auth.query_params.is_empty() {
        let mut pairs = parsed_url.query_pairs_mut();
        for (k, v) in &applied_auth.query_params {
            pairs.append_pair(k, v);
        }
    }

    // 5. Merge headers (Project defaults -> Collection defaults -> Request headers -> Auth headers)
    // Uses HeaderMap::append so duplicate HTTP headers are preserved where protocol allows!
    let mut merged_headers_list: Vec<(String, String)> = Vec::new();
    let request_header_names_lower: HashSet<String> = ctx
        .request
        .headers
        .iter()
        .map(|h| h.name.trim().to_ascii_lowercase())
        .collect();

    for default_h in ctx
        .project
        .settings
        .default_headers
        .iter()
        .chain(ctx.collection.settings.default_headers.iter())
        .filter(|h| h.enabled && !h.name.trim().is_empty())
    {
        if !request_header_names_lower.contains(&default_h.name.trim().to_ascii_lowercase()) {
            merged_headers_list.push((resolve_str(&default_h.name), resolve_str(&default_h.value)));
        }
    }

    for h in ctx
        .request
        .headers
        .iter()
        .filter(|h| h.enabled && !h.name.trim().is_empty())
    {
        merged_headers_list.push((resolve_str(&h.name), resolve_str(&h.value)));
    }
    for (k, v) in applied_auth.headers {
        merged_headers_list.push((k, v));
    }

    let mut header_map = HeaderMap::new();
    for (name, value) in &merged_headers_list {
        let hn = HeaderName::from_str(name.trim())
            .map_err(|e| HttpEngineError::InvalidHeader(name.clone(), e.to_string()))?;
        let hv = HeaderValue::from_str(value)
            .map_err(|e| HttpEngineError::InvalidHeader(name.clone(), e.to_string()))?;
        header_map.append(hn, hv);
    }

    // 6. Build request body
    let mut req_builder = client.request(reqwest_method, parsed_url.clone());

    match &ctx.request.body {
        RequestBody::None => {}
        RequestBody::Raw {
            format,
            content,
            content_type_override,
        } => {
            let rendered_body = resolve_str(content);
            if !header_map.contains_key(reqwest::header::CONTENT_TYPE) {
                let ct = content_type_override
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(match format {
                        RawBodyFormat::Json => "application/json",
                        RawBodyFormat::Xml => "application/xml",
                        RawBodyFormat::Text => "text/plain; charset=utf-8",
                        RawBodyFormat::Raw => "application/octet-stream",
                    });
                if let Ok(hv) = HeaderValue::from_str(ct) {
                    header_map.insert(reqwest::header::CONTENT_TYPE, hv);
                }
            }
            req_builder = req_builder.body(rendered_body);
        }
        RequestBody::FormUrlEncoded { entries } => {
            let pairs: Vec<(String, String)> = entries
                .iter()
                .filter(|e| e.enabled && !e.key.trim().is_empty())
                .map(|e| (resolve_str(&e.key), resolve_str(&e.value)))
                .collect();
            req_builder = req_builder.form(&pairs);
        }
        RequestBody::MultipartFormData { parts } => {
            let mut form = reqwest::multipart::Form::new();
            for p in parts.iter().filter(|p| p.enabled && !p.name.trim().is_empty()) {
                let field_name = resolve_str(&p.name);
                match &p.value {
                    MultipartValue::Text { value } => {
                        let rendered_val = resolve_str(value);
                        let mut part = reqwest::multipart::Part::text(rendered_val);
                        if let Some(ct) = &p.content_type {
                            if !ct.trim().is_empty() {
                                part = part.mime_str(ct).map_err(|e| {
                                    HttpEngineError::InvalidHeader(
                                        "Content-Type".to_string(),
                                        e.to_string(),
                                    )
                                })?;
                            }
                        }
                        form = form.part(field_name, part);
                    }
                    MultipartValue::Binary {
                        blob_id,
                        filename,
                        ..
                    } => {
                        let (meta, bytes) = ctx.db.read_blob_all(*blob_id)?;
                        let mut part =
                            reqwest::multipart::Part::bytes(bytes).file_name(filename.clone());
                        let ct = p
                            .content_type
                            .as_deref()
                            .or(meta.mime_type.as_deref())
                            .unwrap_or("application/octet-stream");
                        part = part.mime_str(ct).map_err(|e| {
                            HttpEngineError::InvalidHeader(
                                "Content-Type".to_string(),
                                e.to_string(),
                            )
                        })?;
                        form = form.part(field_name, part);
                    }
                }
            }
            req_builder = req_builder.multipart(form);
        }
        RequestBody::Binary {
            blob_id,
            content_type,
            ..
        } => {
            let (_, bytes) = ctx.db.read_blob_all(*blob_id)?;
            if !header_map.contains_key(reqwest::header::CONTENT_TYPE) {
                let ct = if content_type.trim().is_empty() {
                    "application/octet-stream"
                } else {
                    content_type.as_str()
                };
                if let Ok(hv) = HeaderValue::from_str(ct) {
                    header_map.insert(reqwest::header::CONTENT_TYPE, hv);
                }
            }
            req_builder = req_builder.body(bytes);
        }
    }

    req_builder = req_builder.headers(header_map);

    // 7. Send request with honest client-observed timing & cancellation
    let started = Instant::now();
    let response = tokio::select! {
        _ = ctx.cancel_token.cancelled() => {
            return Err(HttpEngineError::Cancelled);
        }
        res = req_builder.send() => {
            res.map_err(|e| HttpEngineError::Transport(e.to_string()))?
        }
    };
    let ttfb_ms = started.elapsed().as_millis() as u64;

    let status = response.status();
    let status_code = status.as_u16();
    let status_text = status.canonical_reason().unwrap_or("").to_string();
    let http_version = format!("{:?}", response.version());
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);

    let mut resp_headers: Vec<(String, String)> = Vec::new();
    let mut raw_header_lines: Vec<String> = Vec::new();
    raw_header_lines.push(format!("{http_version} {status_code} {status_text}"));
    for (k, v) in response.headers() {
        let ks = k.as_str().to_string();
        let vs = String::from_utf8_lossy(v.as_bytes()).to_string();
        raw_header_lines.push(format!("{ks}: {vs}"));
        resp_headers.push((ks, vs));
    }
    let raw_headers = Some(raw_header_lines.join("\r\n"));

    // 8. Stream response body into a temporary pipe / chunked buffer and ingest into SQLite blobs
    // Note: For responses of arbitrary size, we stream chunks into a temp file if > 4 MiB so RAM stays bounded,
    // then stream directly into SQLite `blob_chunks`!
    let download_start = Instant::now();
    let mut body_stream = response.bytes_stream();
    let mut preview_buf: Vec<u8> = Vec::new();
    let mut preview_truncated = false;
    let mut mem_buf: Vec<u8> = Vec::new();
    let mut spool_file: Option<std::fs::File> = None;
    let mut spool_path: Option<std::path::PathBuf> = None;
    const MEM_SPOOL_THRESHOLD: usize = 4 * 1024 * 1024;

    while let Some(chunk_res) = tokio::select! {
        _ = ctx.cancel_token.cancelled() => {
            if let Some(p) = spool_path.take() {
                let _ = std::fs::remove_file(p);
            }
            return Err(HttpEngineError::Cancelled);
        }
        next = body_stream.next() => next
    } {
        let chunk = chunk_res.map_err(|e| HttpEngineError::Transport(e.to_string()))?;

        if preview_buf.len() < MAX_INLINE_PREVIEW_BYTES {
            let remaining = MAX_INLINE_PREVIEW_BYTES - preview_buf.len();
            if chunk.len() <= remaining {
                preview_buf.extend_from_slice(&chunk);
            } else {
                preview_buf.extend_from_slice(&chunk[..remaining]);
                preview_truncated = true;
            }
        } else if !chunk.is_empty() {
            preview_truncated = true;
        }

        if let Some(file) = spool_file.as_mut() {
            std::io::Write::write_all(file, &chunk)?;
        } else if mem_buf.len() + chunk.len() > MEM_SPOOL_THRESHOLD {
            let tmp = std::env::temp_dir()
                .join(format!("apioteam-stream-{}.tmp", uuid::Uuid::now_v7()));
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .read(true)
                .write(true)
                .open(&tmp)?;
            std::io::Write::write_all(&mut f, &mem_buf)?;
            std::io::Write::write_all(&mut f, &chunk)?;
            mem_buf.clear();
            mem_buf.shrink_to_fit();
            spool_path = Some(tmp);
            spool_file = Some(f);
        } else {
            mem_buf.extend_from_slice(&chunk);
        }
    }

    let download_ms = download_start.elapsed().as_millis() as u64;
    let total_ms = started.elapsed().as_millis() as u64;

    let blob_meta = if let Some(mut f) = spool_file {
        use std::io::Seek;
        f.seek(std::io::SeekFrom::Start(0))?;
        let meta = ctx
            .db
            .write_blob(&mut f, content_type.as_deref(), None)?;
        drop(f);
        if let Some(p) = spool_path.take() {
            let _ = std::fs::remove_file(p);
        }
        Some(meta)
    } else if !mem_buf.is_empty() {
        Some(
            ctx.db
                .write_blob(Cursor::new(&mem_buf), content_type.as_deref(), None)?,
        )
    } else {
        None
    };

    let (body_size, body_hash, body_blob_id) = match blob_meta {
        Some(m) => (m.total_size, Some(m.blake3_hash), Some(m.id)),
        None => (0, None, None),
    };

    // 9. Persist ResponseRecord with REDACTED request snapshot (never log or store secrets!)
    secret_values.extend(auth_secrets);
    let redactor = SecretRedactor::new(secret_values);
    let redacted_url = redactor.redact(parsed_url.as_str());
    let redacted_headers: Vec<(String, String)> = merged_headers_list
        .into_iter()
        .map(|(k, v)| (k, redactor.redact(&v)))
        .collect();
    let request_snapshot = serde_json::json!({
        "method": method_str,
        "url": redacted_url,
        "headers": redacted_headers,
    });

    let now = Utc::now();
    let record = ResponseRecord {
        id: ResponseId::new_v7(),
        request_id: ctx.request.id,
        project_id: ctx.request.project_id,
        status_code,
        status_text,
        http_version,
        headers: resp_headers,
        raw_headers,
        content_type: content_type.clone(),
        body_size,
        body_hash,
        body_blob_id,
        timing: ResponseTiming {
            dns_ms: None,
            ttfb_ms: Some(ttfb_ms),
            download_ms: Some(download_ms),
            total_ms,
        },
        received_at: now,
        is_saved_example: false,
        example_name: None,
        sync_enabled: false,
        meta: EntityMeta::new(ctx.client_id),
    };

    ctx.db.insert_response(&record, &request_snapshot)?;

    let preview_text = if is_textual_content(content_type.as_deref(), &preview_buf) {
        Some(String::from_utf8_lossy(&preview_buf).to_string())
    } else {
        None
    };

    let mut unresolved_variables: Vec<String> = unresolved_set.into_iter().collect();
    unresolved_variables.sort();

    Ok(ExecutionOutput {
        response: record,
        preview_text,
        preview_truncated,
        unresolved_variables,
    })
}

/// Dedicated HTTP/1.1 `CONNECT` tunnel probe for testing HTTP proxies / host:port tunnels.
async fn execute_connect_probe(
    ctx: ExecutionContext<'_>,
    raw_target: &str,
    unresolved_set: HashSet<String>,
) -> Result<ExecutionOutput, HttpEngineError> {
    let authority = raw_target
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("")
        .to_string();

    if !authority.contains(':') {
        return Err(HttpEngineError::InvalidUrl(
            raw_target.to_string(),
            "CONNECT requires host:port authority (e.g. proxy.local:8080 or example.com:443)"
                .to_string(),
        ));
    }

    let started = Instant::now();
    let mut stream = tokio::select! {
        _ = ctx.cancel_token.cancelled() => return Err(HttpEngineError::Cancelled),
        res = TcpStream::connect(&authority) => res.map_err(|e| HttpEngineError::Transport(e.to_string()))?,
    };

    let wire = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n\r\n");
    stream.write_all(wire.as_bytes()).await?;

    let mut buf = vec![0u8; 4096];
    let n = tokio::select! {
        _ = ctx.cancel_token.cancelled() => return Err(HttpEngineError::Cancelled),
        res = stream.read(&mut buf) => res.map_err(|e| HttpEngineError::Transport(e.to_string()))?,
    };
    let total_ms = started.elapsed().as_millis() as u64;

    let raw_reply = String::from_utf8_lossy(&buf[..n]).to_string();
    let mut lines = raw_reply.lines();
    let status_line = lines.next().unwrap_or("HTTP/1.1 000");
    let mut parts = status_line.splitn(3, ' ');
    let http_version = parts.next().unwrap_or("HTTP/1.1").to_string();
    let status_code = parts
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let status_text = parts.next().unwrap_or("").to_string();

    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }

    let now = Utc::now();
    let record = ResponseRecord {
        id: ResponseId::new_v7(),
        request_id: ctx.request.id,
        project_id: ctx.request.project_id,
        status_code,
        status_text,
        http_version,
        headers,
        raw_headers: Some(raw_reply.clone()),
        content_type: Some("text/plain".to_string()),
        body_size: 0,
        body_hash: None,
        body_blob_id: None,
        timing: ResponseTiming {
            dns_ms: None,
            ttfb_ms: Some(total_ms),
            download_ms: Some(0),
            total_ms,
        },
        received_at: now,
        is_saved_example: false,
        example_name: None,
        sync_enabled: false,
        meta: EntityMeta::new(ctx.client_id),
    };

    ctx.db.insert_response(
        &record,
        &serde_json::json!({ "method": "CONNECT", "target": authority }),
    )?;

    let mut unresolved_variables: Vec<String> = unresolved_set.into_iter().collect();
    unresolved_variables.sort();

    Ok(ExecutionOutput {
        response: record,
        preview_text: Some(raw_reply),
        preview_truncated: false,
        unresolved_variables,
    })
}

fn build_http_client(
    tls: &TlsSettings,
    proxy: &ProxySettings,
    timeout_ms: u64,
    follow_redirects: bool,
    max_redirects: usize,
    secrets: &dyn SecretStore,
) -> Result<reqwest::Client, HttpEngineError> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms.max(100)))
        .danger_accept_invalid_certs(!tls.verify_certificates);

    if follow_redirects {
        builder = builder.redirect(reqwest::redirect::Policy::limited(max_redirects));
    } else {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }

    if let Some(ca_path) = &tls.custom_ca_pem_path {
        if !ca_path.trim().is_empty() {
            let pem = std::fs::read(ca_path).map_err(|e| {
                HttpEngineError::ClientConfig(format!("failed to read custom CA PEM '{ca_path}': {e}"))
            })?;
            let cert = reqwest::Certificate::from_pem(&pem).map_err(|e| {
                HttpEngineError::ClientConfig(format!("invalid custom CA PEM: {e}"))
            })?;
            builder = builder.add_root_certificate(cert);
        }
    }

    if let Some(cert_path) = &tls.client_cert_pem_path {
        if !cert_path.trim().is_empty() {
            let mut pem_bundle = std::fs::read(cert_path).map_err(|e| {
                HttpEngineError::ClientConfig(format!(
                    "failed to read client cert PEM '{cert_path}': {e}"
                ))
            })?;
            if let Some(key_ref) = &tls.client_key_ref {
                if let Some(key_pem) = secrets.get(key_ref)? {
                    pem_bundle.push(b'\n');
                    pem_bundle.extend_from_slice(key_pem.expose_secret().as_bytes());
                }
            }
            let identity = reqwest::Identity::from_pem(&pem_bundle).map_err(|e| {
                HttpEngineError::ClientConfig(format!("invalid mTLS identity PEM: {e}"))
            })?;
            builder = builder.identity(identity);
        }
    }

    match proxy.mode {
        ProxyMode::System => {}
        ProxyMode::Direct => {
            builder = builder.no_proxy();
        }
        ProxyMode::Custom => {
            if let Some(url) = &proxy.url {
                if !url.trim().is_empty() {
                    let mut p = reqwest::Proxy::all(url.trim()).map_err(|e| {
                        HttpEngineError::ClientConfig(format!("invalid proxy URL '{url}': {e}"))
                    })?;
                    if let Some(auth_ref) = &proxy.auth_ref {
                        if let Some(cred) = secrets.get(auth_ref)? {
                            if let Some((u, pw)) = cred.expose_secret().split_once(':') {
                                p = p.basic_auth(u, pw);
                            }
                        }
                    }
                    builder = builder.proxy(p);
                }
            }
        }
    }

    builder
        .build()
        .map_err(|e| HttpEngineError::ClientConfig(e.to_string()))
}

fn is_textual_content(content_type: Option<&str>, sample: &[u8]) -> bool {
    if let Some(ct) = content_type {
        let lower = ct.to_ascii_lowercase();
        if lower.starts_with("text/")
            || lower.contains("json")
            || lower.contains("xml")
            || lower.contains("yaml")
            || lower.contains("javascript")
            || lower.contains("ecmascript")
            || lower.contains("x-www-form-urlencoded")
            || lower.contains("svg")
        {
            return true;
        }
        if lower.starts_with("image/")
            || lower.starts_with("audio/")
            || lower.starts_with("video/")
            || lower.contains("octet-stream")
            || lower.contains("pdf")
            || lower.contains("zip")
        {
            return false;
        }
    }
    // Heuristic: valid UTF-8 with no NUL bytes
    !sample.contains(&0) && std::str::from_utf8(sample).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use apio_domain::{
        AuthConfig, HeaderItem, JwtAlgorithm, JwtPlacement, KeyValueItem, OAuth1SignatureMethod,
        OAuth2GrantType, PkceMethod, SecretRef, SecretScope, Variable,
    };
    use apio_secrets::InMemorySecretStore;
    use tempfile::tempdir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use uuid::Uuid;

    async fn spawn_echo_server() -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 65536];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req_text = String::from_utf8_lossy(&buf[..n]).to_string();

                    let (status, content_type, body) = if req_text.starts_with("POST /oauth/token ")
                    {
                        (
                            "200 OK",
                            "application/json",
                            r#"{"access_token":"tok_oauth2_live","refresh_token":"ref_123","expires_in":3600}"#.to_string(),
                        )
                    } else {
                        let json = serde_json::json!({ "echo": req_text }).to_string();
                        ("200 OK", "application/json", json)
                    };

                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nX-Test-Header: a\r\nX-Test-Header: b\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn executes_http_with_variables_headers_body_jwt_oauth1_and_oauth2() {
        let (base_url, server_handle) = spawn_echo_server().await;
        let dir = tempdir().unwrap();
        let db = SqliteDatabase::open(dir.path().join("http_test.db")).unwrap();
        let cid = db.ensure_client_id().unwrap();
        let secrets = InMemorySecretStore::new();

        let mut proj = db.create_project("HttpProj", "", cid).unwrap();
        proj.variables.push(Variable::new_plain("host", "http://wrong.invalid"));
        proj.variables.push(Variable::new_plain("env_tag", "prod"));
        proj = db.update_project(proj, cid).unwrap();

        let mut col = db.create_collection(proj.id, "Echo", "", cid).unwrap();
        // Collection variable overrides project variable!
        col.variables.push(Variable::new_plain("host", &base_url));
        col = db.update_collection(col, cid).unwrap();

        // 1. POST JSON + duplicate headers + variable substitution + JWT HS256 auth
        let jwt_secret_ref = SecretRef::new(SecretScope::RequestAuth, "jwt:req1");
        secrets
            .set(&jwt_secret_ref, secrecy::SecretString::from("my-hs256-secret".to_string()))
            .unwrap();

        let mut req = db
            .create_request(
                col.id,
                "Create Item",
                HttpMethod::Post,
                "{{host}}/items?env={{env_tag}}",
                cid,
            )
            .unwrap();
        req.query_params.push(KeyValueItem {
            id: Uuid::now_v7(),
            key: "extra".into(),
            value: "yes".into(),
            enabled: true,
            description: None,
        });
        req.headers.push(HeaderItem {
            id: Uuid::now_v7(),
            name: "X-Custom".into(),
            value: "one".into(),
            enabled: true,
            is_default: false,
            description: None,
        });
        req.headers.push(HeaderItem {
            id: Uuid::now_v7(),
            name: "X-Custom".into(),
            value: "two".into(),
            enabled: true,
            is_default: false,
            description: None,
        });
        req.auth = AuthConfig::JwtBearer {
            algorithm: JwtAlgorithm::Hs256,
            payload_json: r#"{"sub":"alice","tag":"{{env_tag}}"}"#.into(),
            headers_json: None,
            secret_or_private_key_ref: jwt_secret_ref,
            secret_is_base64: false,
            add_to: JwtPlacement::Header,
            header_prefix: "Bearer".into(),
        };
        req.body = RequestBody::Raw {
            format: RawBodyFormat::Json,
            content: r#"{"hello":"{{env_tag}}"}"#.into(),
            content_type_override: None,
        };

        let out = execute_request(ExecutionContext {
            request: &req,
            project: &proj,
            collection: &col,
            db: &db,
            secrets: &secrets,
            client_id: cid,
            cancel_token: CancellationToken::new(),
        })
        .await
        .unwrap();

        assert_eq!(out.response.status_code, 200);
        assert!(out.unresolved_variables.is_empty());
        let preview = out.preview_text.unwrap();
        assert!(preview.contains("POST /items?env=prod&extra=yes"));
        assert!(preview.contains(r#"{\"hello\":\"prod\"}"#));
        assert!(preview.to_ascii_lowercase().contains("authorization: bearer eyj"));
        // Verify response duplicate headers preserved
        let x_test_count = out
            .response
            .headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("x-test-header"))
            .count();
        assert_eq!(x_test_count, 2);

        // Verify original request URL still has {{host}} untouched
        assert_eq!(req.url, "{{host}}/items?env={{env_tag}}");

        // 2. OAuth 1.0a HMAC-SHA256 + custom HTTP method
        let cs_ref = SecretRef::new(SecretScope::RequestAuth, "oauth1:cs");
        secrets
            .set(&cs_ref, secrecy::SecretString::from("consumer_secret_val".to_string()))
            .unwrap();
        req.method = HttpMethod::Custom("PURGE".into());
        req.body = RequestBody::None;
        req.auth = AuthConfig::OAuth1 {
            signature_method: OAuth1SignatureMethod::HmacSha256,
            consumer_key: "ck_123".into(),
            consumer_secret_ref: cs_ref,
            access_token: None,
            token_secret_ref: None,
            callback_url: None,
            realm: Some("api".into()),
            add_params_to_header: true,
        };
        let out_oauth1 = execute_request(ExecutionContext {
            request: &req,
            project: &proj,
            collection: &col,
            db: &db,
            secrets: &secrets,
            client_id: cid,
            cancel_token: CancellationToken::new(),
        })
        .await
        .unwrap();
        let p1 = out_oauth1.preview_text.unwrap();
        assert!(p1.contains("PURGE /items"));
        assert!(p1.contains("OAuth realm="));
        assert!(p1.contains("HMAC-SHA256"));

        // 3. OAuth 2.0 Client Credentials auto-fetch & keyring caching
        let o2_secret_ref = SecretRef::new(SecretScope::RequestAuth, "o2:secret");
        let o2_cache_ref = SecretRef::new(SecretScope::RequestAuth, "o2:cache");
        secrets
            .set(&o2_secret_ref, secrecy::SecretString::from("s3cr3t".to_string()))
            .unwrap();
        req.method = HttpMethod::Get;
        req.auth = AuthConfig::OAuth2 {
            grant_type: OAuth2GrantType::ClientCredentials,
            auth_url: None,
            token_url: "{{host}}/oauth/token".into(),
            client_id: "my-client".into(),
            client_secret_ref: Some(o2_secret_ref),
            redirect_uri: None,
            scopes: vec!["read".into()],
            use_pkce: true,
            pkce_method: PkceMethod::S256,
            audience: None,
            token_cache_ref: o2_cache_ref.clone(),
            header_prefix: "Bearer".into(),
        };
        let out_o2 = execute_request(ExecutionContext {
            request: &req,
            project: &proj,
            collection: &col,
            db: &db,
            secrets: &secrets,
            client_id: cid,
            cancel_token: CancellationToken::new(),
        })
        .await
        .unwrap();
        assert!(out_o2.preview_text.unwrap().contains("tok_oauth2_live"));
        assert!(secrets.get(&o2_cache_ref).unwrap().is_some());

        // Verify response history persisted in SQLite (3 executions)
        let history = db.list_request_responses(req.id, None, 10).unwrap();
        assert_eq!(history.len(), 3);

        server_handle.abort();
    }
}
