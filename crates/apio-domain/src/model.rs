use crate::id::{BlobId, ClientId, CollectionId, ProjectId, RequestId, ResponseId};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

/// Audit and synchronization metadata required on every primary entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EntityMeta {
    pub revision: u64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub updated_by: ClientId,
    pub deleted: bool,
}

impl EntityMeta {
    pub fn new(updated_by: ClientId) -> Self {
        let now = Utc::now();
        Self {
            revision: 1,
            created_at: now,
            updated_at: now,
            updated_by,
            deleted: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Project,
    Collection,
    Request,
    Response,
}

impl EntityKind {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Collection => "collection",
            Self::Request => "request",
            Self::Response => "response",
        }
    }
}

/// Visual/local persistence state of an entity in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EntitySaveState {
    Clean,
    New,
    Draft,
    PendingSync,
    Conflicted,
}

/// Opaque reference to a secret stored in the OS credential store.
/// Never stores raw secret material.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
pub struct SecretRef {
    pub scope: SecretScope,
    pub key: String,
}

impl SecretRef {
    pub fn new(scope: SecretScope, key: impl Into<String>) -> Self {
        Self {
            scope,
            key: key.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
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

/// Variable defined at Project or Collection level (no Postman Environments).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Variable {
    #[ts(type = "string")]
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    pub is_secret: bool,
    /// Plaintext value when `is_secret == false`. Always `None` when `is_secret == true`.
    pub value: Option<String>,
    /// Keyring reference when `is_secret == true`.
    pub secret_ref: Option<SecretRef>,
    pub description: Option<String>,
}

impl Variable {
    pub fn new_plain(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            id: Uuid::now_v7(),
            name: name.into(),
            enabled: true,
            is_secret: false,
            value: Some(value.into()),
            secret_ref: None,
            description: None,
        }
    }

    pub fn new_secret(name: impl Into<String>, secret_ref: SecretRef) -> Self {
        Self {
            id: Uuid::now_v7(),
            name: name.into(),
            enabled: true,
            is_secret: true,
            value: None,
            secret_ref: Some(secret_ref),
            description: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct KeyValueItem {
    #[ts(type = "string")]
    pub id: Uuid,
    pub key: String,
    pub value: String,
    pub enabled: bool,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct HeaderItem {
    #[ts(type = "string")]
    pub id: Uuid,
    pub name: String,
    pub value: String,
    pub enabled: bool,
    pub is_default: bool,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TlsSettings {
    pub verify_certificates: bool,
    pub custom_ca_pem_path: Option<String>,
    pub client_cert_pem_path: Option<String>,
    pub client_key_ref: Option<SecretRef>,
}

impl Default for TlsSettings {
    fn default() -> Self {
        Self {
            verify_certificates: true,
            custom_ca_pem_path: None,
            client_cert_pem_path: None,
            client_key_ref: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    #[default]
    System,
    Direct,
    Custom,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProxySettings {
    pub mode: ProxyMode,
    pub url: Option<String>,
    pub auth_ref: Option<SecretRef>,
    pub no_proxy: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectSettings {
    pub default_headers: Vec<HeaderItem>,
    pub default_timeout_ms: Option<u64>,
    pub follow_redirects: Option<bool>,
    pub max_redirects: Option<u32>,
    pub tls: TlsSettings,
    pub proxy: ProxySettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub description: String,
    pub variables: Vec<Variable>,
    pub settings: ProjectSettings,
    #[serde(flatten)]
    pub meta: EntityMeta,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CollectionSettings {
    pub default_auth: Option<AuthConfig>,
    pub default_headers: Vec<HeaderItem>,
    pub tls_override: Option<TlsSettings>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum HttpMethod {
    #[default]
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

impl HttpMethod {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Head => "HEAD",
            Self::Options => "OPTIONS",
            Self::Trace => "TRACE",
            Self::Connect => "CONNECT",
            Self::Custom(s) => s.as_str(),
        }
    }

    pub fn from_method_str(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "GET" => Self::Get,
            "POST" => Self::Post,
            "PUT" => Self::Put,
            "PATCH" => Self::Patch,
            "DELETE" => Self::Delete,
            "HEAD" => Self::Head,
            "OPTIONS" => Self::Options,
            "TRACE" => Self::Trace,
            "CONNECT" => Self::Connect,
            other => Self::Custom(other.to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyPlacement {
    Header,
    Query,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum JwtAlgorithm {
    Hs256,
    Hs384,
    Hs512,
    Rs256,
    Rs384,
    Rs512,
    Es256,
    Es384,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum JwtPlacement {
    Header,
    Query,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum OAuth1SignatureMethod {
    HmacSha1,
    HmacSha256,
    Plaintext,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum OAuth2GrantType {
    AuthorizationCodePkce,
    AuthorizationCode,
    ClientCredentials,
    RefreshToken,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PkceMethod {
    #[default]
    S256,
    Plain,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthConfig {
    #[default]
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
        prefix: Option<String>,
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
        pkce_method: PkceMethod,
        audience: Option<String>,
        token_cache_ref: SecretRef,
        header_prefix: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RawBodyFormat {
    Raw,
    Json,
    Xml,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MultipartValue {
    Text {
        value: String,
    },
    Binary {
        blob_id: BlobId,
        filename: String,
        byte_length: u64,
        blake3_hash: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MultipartPart {
    #[ts(type = "string")]
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    pub content_type: Option<String>,
    pub value: MultipartValue,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RequestBody {
    #[default]
    None,
    Raw {
        format: RawBodyFormat,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RequestSettings {
    pub timeout_ms: Option<u64>,
    pub follow_redirects: Option<bool>,
    pub max_redirects: Option<u32>,
    pub encode_url: bool,
    pub tls_override: Option<TlsSettings>,
    pub proxy_override: Option<ProxySettings>,
}

impl Default for RequestSettings {
    fn default() -> Self {
        Self {
            timeout_ms: None,
            follow_redirects: None,
            max_redirects: None,
            encode_url: true,
            tls_override: None,
            proxy_override: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResponseTiming {
    pub dns_ms: Option<u64>,
    pub ttfb_ms: Option<u64>,
    pub download_ms: Option<u64>,
    pub total_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResponseRecord {
    pub id: ResponseId,
    pub request_id: RequestId,
    pub project_id: ProjectId,
    pub status_code: u16,
    pub status_text: String,
    pub http_version: String,
    pub headers: Vec<(String, String)>,
    pub raw_headers: Option<String>,
    pub content_type: Option<String>,
    pub body_size: u64,
    pub body_hash: Option<String>,
    pub body_blob_id: Option<BlobId>,
    pub timing: ResponseTiming,
    pub received_at: DateTime<Utc>,
    pub is_saved_example: bool,
    pub example_name: Option<String>,
    pub sync_enabled: bool,
    #[serde(flatten)]
    pub meta: EntityMeta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Tombstone {
    #[ts(type = "string")]
    pub entity_id: Uuid,
    pub entity_type: EntityKind,
    pub project_id: Option<ProjectId>,
    pub deleted_at: DateTime<Utc>,
    pub deleted_by: ClientId,
    pub deleted_revision: u64,
}

// -----------------------------------------------------------------------------
// Lightweight Tree & Workspace DTOs (for thin React UI projection)
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TreeRequestNode {
    pub id: RequestId,
    pub collection_id: CollectionId,
    pub project_id: ProjectId,
    pub name: String,
    pub method: String,
    pub save_state: EntitySaveState,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TreeCollectionNode {
    pub id: CollectionId,
    pub project_id: ProjectId,
    pub name: String,
    pub save_state: EntitySaveState,
    pub created_at: DateTime<Utc>,
    pub requests: Vec<TreeRequestNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TreeProjectNode {
    pub id: ProjectId,
    pub name: String,
    pub save_state: EntitySaveState,
    pub created_at: DateTime<Utc>,
    pub collections: Vec<TreeCollectionNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TreeOverview {
    pub projects: Vec<TreeProjectNode>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AppInfo {
    pub app_version: String,
    pub database_path: String,
    pub is_portable: bool,
    pub client_id: ClientId,
    pub theme: ThemePreference,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RequestDocument {
    pub request: Request,
    pub has_draft: bool,
    pub save_state: EntitySaveState,
    pub project_name: String,
    pub collection_name: String,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UndoRedoState {
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UncommittedDraftSummary {
    pub entity_type: EntityKind,
    #[ts(type = "string")]
    pub entity_id: Uuid,
    pub name: String,
    pub project_id: ProjectId,
    pub project_name: String,
    pub updated_at: DateTime<Utc>,
}

/// User-configurable desktop keyboard shortcuts (persisted in SQLite `app_settings`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct KeyboardShortcuts {
    pub new_project: String,
    pub new_collection: String,
    pub new_request: String,
    pub save: String,
    pub save_as: String,
    pub next_tab: String,
    pub prev_tab: String,
    pub close_tab: String,
    pub send_request: String,
    pub undo: String,
    pub redo: String,
    pub toggle_history: String,
    pub open_settings: String,
}

impl Default for KeyboardShortcuts {
    fn default() -> Self {
        Self {
            new_project: "Ctrl+Shift+P".to_string(),
            new_collection: "Ctrl+Shift+N".to_string(),
            new_request: "Ctrl+N".to_string(),
            save: "Ctrl+S".to_string(),
            save_as: "Ctrl+Shift+S".to_string(),
            next_tab: "Ctrl+Tab".to_string(),
            prev_tab: "Ctrl+Shift+Tab".to_string(),
            close_tab: "Ctrl+W".to_string(),
            send_request: "Ctrl+Enter".to_string(),
            undo: "Ctrl+Z".to_string(),
            redo: "Ctrl+Shift+Z".to_string(),
            toggle_history: "Ctrl+J".to_string(),
            open_settings: "Ctrl+,".to_string(),
        }
    }
}

