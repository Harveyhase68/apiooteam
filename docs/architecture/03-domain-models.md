# 03. Rust Domain Models

All domain types live in `crates/apio-domain` with **zero I/O, database, network, or UI framework dependencies**. Every serializable DTO shared with TypeScript is exported cleanly (e.g., via `ts-rs` or `specta`) so Rust remains the single source of truth.

---

## 1. Identity & Audit Primitives

Strongly typed UUIDv7 wrappers prevent accidentally passing a `CollectionId` where a `RequestId` is expected.

```rust
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! define_id {
    ($name:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            pub fn new_v7() -> Self {
                Self(Uuid::now_v7())
            }
        }
    };
}

define_id!(ProjectId);
define_id!(CollectionId);
define_id!(RequestId);
define_id!(ResponseId);
define_id!(BlobId);
define_id!(ClientId);
define_id!(RepositoryId);
define_id!(LockId);
define_id!(ConflictId);
define_id!(ProviderId);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityMeta {
    pub revision: u64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub updated_by: ClientId,
    pub deleted: bool,
}
```

---

## 2. Variables (Project & Collection Level Only — No Environments)

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variable {
    pub id: Uuid,                        // UUIDv7 for stable merge identity even if renamed
    pub name: String,                    // Matched by {{variable_name}}
    pub enabled: bool,
    pub is_secret: bool,
    /// Plain value when `is_secret == false`. Always `None` in exports when `is_secret == true`.
    pub value: Option<String>,
    /// Key inside OS credential store when `is_secret == true`.
    pub secret_ref: Option<SecretRef>,
    pub description: Option<String>,
}

/// Opaque reference to a credential stored in the OS keyring.
/// Never holds raw secret material!
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SecretRef {
    pub scope: SecretScope,
    pub key: String, // e.g. "var:<project_id>:<variable_id>" or "auth:<request_id>:bearer_token"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretScope {
    ProjectVariable,
    CollectionVariable,
    RequestAuth,
    CollectionAuth,
    StorageProvider,
    TlsClientCert,
    ProxyAuth,
}
```

### Variable Resolution Rules
1. Parse `{{variable_name}}` (trimmed identifier; escaped `\{{...}}` supported as literal).
2. Resolution order:
   1. Enabled `Collection.variables` where `name == variable_name`.
   2. Enabled `Project.variables` where `name == variable_name`.
3. Resolution runs **in Rust at request execution time** against an ephemeral `ResolvedRequest` struct; the stored `Request` definition is **never mutated**.
4. Resolved secret values are wrapped in a `SecretString` (using `secrecy` / `zeroize`) and registered in an execution-scoped **Redaction Set** so logs and `request_snapshot_json` automatically replace secret occurrences with `"[REDACTED]"`.

---

## 3. Project & Collection Models

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub description: String,
    pub variables: Vec<Variable>,
    pub settings: ProjectSettings,
    #[serde(flatten)]
    pub meta: EntityMeta,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettings {
    pub default_headers: Vec<HeaderItem>,
    pub default_timeout_ms: Option<u64>,
    pub follow_redirects: Option<bool>,
    pub max_redirects: Option<u32>,
    pub tls: TlsSettings,
    pub proxy: ProxySettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub id: CollectionId,
    pub project_id: ProjectId,
    pub name: String,
    pub description: String,
    pub sort_order: i64,
    pub variables: Vec<Variable>,
    pub settings: CollectionSettings,
    #[serde(flatten)]
    pub meta: EntityMeta,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionSettings {
    pub default_auth: Option<AuthConfig>,
    pub default_headers: Vec<HeaderItem>,
    pub tls_override: Option<TlsSettings>,
}
```

---

## 4. Request, Headers, Auth & Body Models

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: RequestId,
    pub collection_id: CollectionId,
    pub project_id: ProjectId,
    pub name: String,
    pub description: String,
    pub sort_order: i64,
    pub method: HttpMethod,
    pub url: String,
    pub query_params: Vec<KeyValueItem>,
    pub headers: Vec<HeaderItem>,
    pub auth: AuthConfig,
    pub body: RequestBody,
    pub settings: RequestSettings,
    #[serde(flatten)]
    pub meta: EntityMeta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
    Trace,
    Connect,
    Custom(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyValueItem {
    pub id: Uuid, // UUIDv7 for stable diffing/reordering
    pub key: String,
    pub value: String,
    pub enabled: bool,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeaderItem {
    pub id: Uuid,
    pub name: String,
    pub value: String,
    pub enabled: bool,
    pub is_default: bool, // Distinguishes user-editable/deletable default headers (User-Agent, Accept, etc.)
    pub description: Option<String>,
}
```

### Authentication Model (Secret-Safe by Construction)

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthConfig {
    None,
    InheritFromCollection,
    ApiKey {
        key_name: String,
        placement: ApiKeyPlacement,
        value_ref: SecretRef,
    },
    Basic {
        username: String,
        password_ref: SecretRef,
    },
    Bearer {
        token_ref: SecretRef,
        prefix: Option<String>, // Default "Bearer"
    },
    JwtBearer {
        algorithm: JwtAlgorithm,
        payload_json: String,
        headers_json: Option<String>,
        secret_or_private_key_ref: SecretRef,
        secret_is_base64: bool,
        add_to: JwtPlacement,
        header_prefix: String,
    },
    OAuth1 {
        signature_method: OAuth1SignatureMethod,
        consumer_key: String,
        consumer_secret_ref: SecretRef,
        access_token: Option<String>,
        token_secret_ref: Option<SecretRef>,
        callback_url: Option<String>,
        realm: Option<String>,
        add_params_to_header: bool,
    },
    OAuth2 {
        grant_type: OAuth2GrantType,
        auth_url: Option<String>,
        token_url: String,
        client_id: String,
        client_secret_ref: Option<SecretRef>,
        redirect_uri: Option<String>,
        scopes: Vec<String>,
        use_pkce: bool,
        pkce_method: PkceMethod, // S256 (default) | Plain
        audience: Option<String>,
        token_cache_ref: SecretRef, // Stores access_token + refresh_token + expires_at in OS keyring
        header_prefix: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyPlacement {
    Header,
    Query,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OAuth2GrantType {
    AuthorizationCodePkce,
    AuthorizationCode,
    ClientCredentials,
    RefreshToken,
}
```

### Request Body Model

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RequestBody {
    None,
    Raw {
        format: RawBodyFormat, // Raw | Json | Xml | Text
        content: String,
        content_type_override: Option<String>,
    },
    Binary {
        blob_id: BlobId,
        filename: Option<String>,
        content_type: String,
        byte_length: u64,
        blake3_hash: String,
    },
    FormUrlEncoded {
        entries: Vec<KeyValueItem>,
    },
    MultipartFormData {
        parts: Vec<MultipartPart>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultipartPart {
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    pub content_type: Option<String>,
    pub value: MultipartValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MultipartValue {
    Text { value: String },
    Binary {
        blob_id: BlobId,
        filename: String,
        byte_length: u64,
        blake3_hash: String,
    },
}
```

### Network / TLS / Proxy Settings

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestSettings {
    pub timeout_ms: Option<u64>,
    pub follow_redirects: Option<bool>,
    pub max_redirects: Option<u32>,
    pub encode_url: bool,
    pub tls_override: Option<TlsSettings>,
    pub proxy_override: Option<ProxySettings>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TlsSettings {
    pub verify_certificates: bool,          // Default: true
    pub custom_ca_pem_path: Option<String>,
    pub client_cert_pem_path: Option<String>,
    pub client_key_ref: Option<SecretRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxySettings {
    pub mode: ProxyMode, // System | Direct | Custom
    pub url: Option<String>,
    pub auth_ref: Option<SecretRef>,
    pub no_proxy: Vec<String>,
}
```

---

## 5. Response, Timing & Tombstone Models

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponseRecord {
    pub id: ResponseId,
    pub request_id: RequestId,
    pub project_id: ProjectId,
    pub status_code: u16,
    pub status_text: String,
    pub http_version: String,
    pub headers: Vec<(String, String)>, // Preserves order and duplicate header names
    pub raw_headers: Option<String>,
    pub content_type: Option<String>,
    pub body_size: u64,
    pub body_hash: Option<String>,      // BLAKE3 hex
    pub body_blob_id: Option<BlobId>,
    pub timing: ResponseTiming,
    pub received_at: DateTime<Utc>,
    pub is_saved_example: bool,
    pub example_name: Option<String>,
    pub sync_enabled: bool,
    #[serde(flatten)]
    pub meta: EntityMeta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponseTiming {
    pub dns_ms: Option<u64>,
    pub ttfb_ms: Option<u64>,           // Client-observed time to first response header byte
    pub download_ms: Option<u64>,       // Body stream duration
    pub total_ms: u64,                  // Total client-observed round trip (NOT server processing time)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tombstone {
    pub entity_id: Uuid,
    pub entity_type: EntityKind,
    pub project_id: Option<ProjectId>,
    pub deleted_at: DateTime<Utc>,
    pub deleted_by: ClientId,
    pub deleted_revision: u64,
}
```

---

## 6. Canonical Content Hashing (Deterministic Across Platforms)

To reliably detect real semantic changes without spurious sync diffs (e.g., key ordering differences or local-only metadata):
1. Strip volatile/local-only fields (`revision`, `updated_at`, `updated_by`, local `blob_id` — use `blake3_hash` instead of local `blob_id`!).
2. Serialize the syncable payload to **canonical JSON** (RFC 8785 / JCS: sorted object keys, no extra whitespace, UTF-8).
3. Compute **BLAKE3** hex digest (`content_hash`).

Two clients making the exact same edit produce the exact same `content_hash`, enabling clean convergent merges without false conflicts.
