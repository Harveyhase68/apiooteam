use apio_domain::{
    ApiKeyPlacement, AuthConfig, ClientId, Collection, CollectionId, CollectionSettings,
    EntityKind, EntityMeta, HeaderItem, HttpMethod, JwtAlgorithm, JwtPlacement, KeyValueItem,
    OAuth1SignatureMethod, OAuth2GrantType, PkceMethod, Project, ProjectId, ProjectSettings,
    ProxyMode, ProxySettings, RawBodyFormat, RepositoryId, RequestId, RequestSettings, ResponseId,
    ResponseTiming, SecretRef, SecretScope, TlsSettings, Variable,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

pub const FORMAT_VERSION: u32 = 1;

// -----------------------------------------------------------------------------
// Repository & Per-Project Manifests
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryProjectSummary {
    pub id: ProjectId,
    pub name: String,
    pub project_revision: u64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientSyncSummary {
    pub label: Option<String>,
    pub last_synced_revision: u64,
    pub last_seen_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryManifest {
    pub format_version: u32,
    pub repository_id: RepositoryId,
    pub global_revision: u64,
    pub tombstone_horizon_revision: u64,
    pub updated_at: DateTime<Utc>,
    pub projects: Vec<RepositoryProjectSummary>,
    pub clients: BTreeMap<String, ClientSyncSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestObjectEntry {
    pub revision: u64,
    pub content_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestTombstoneEntry {
    pub entity_type: EntityKind,
    pub deleted_revision: u64,
    pub deleted_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectManifestObjects {
    pub project: ManifestObjectEntry,
    pub collections: BTreeMap<String, ManifestObjectEntry>,
    pub requests: BTreeMap<String, ManifestObjectEntry>,
    pub responses: BTreeMap<String, ManifestObjectEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub format_version: u32,
    pub project_id: ProjectId,
    pub project_revision: u64,
    pub tombstone_horizon_revision: u64,
    pub updated_at: DateTime<Utc>,
    pub updated_by: ClientId,
    pub objects: ProjectManifestObjects,
    pub tombstones: BTreeMap<String, ManifestTombstoneEntry>,
    pub clients: BTreeMap<String, ClientSyncSummary>,
}

// -----------------------------------------------------------------------------
// Externalized Binary Assets (Never Base64 in JSON!)
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRef {
    /// Relative path inside the project/package folder, e.g. `assets/7f/7f4e9a...bin.zst`
    pub path: String,
    pub blake3: String,
    pub sha256: Option<String>,
    /// `"none"` or `"zstd"`
    pub compression: String,
    pub byte_length: u64,
    pub stored_size: u64,
    pub mime_type: Option<String>,
    pub filename: Option<String>,
}

// -----------------------------------------------------------------------------
// Secret-Stripped Portable Entity Files
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportVariable {
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    pub is_secret: bool,
    /// Always `None` when `is_secret == true` so secrets are never leaked into JSON.
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub secret_placeholder: bool,
    pub description: Option<String>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl ExportVariable {
    pub fn from_domain(v: &Variable) -> Self {
        Self {
            id: v.id,
            name: v.name.clone(),
            enabled: v.enabled,
            is_secret: v.is_secret,
            value: if v.is_secret { None } else { v.value.clone() },
            secret_placeholder: v.is_secret,
            description: v.description.clone(),
        }
    }

    pub fn into_domain(self, scope: SecretScope, owner_id: &str) -> Variable {
        let secret_ref = if self.is_secret {
            Some(SecretRef::new(scope, format!("var:{owner_id}:{}", self.id)))
        } else {
            None
        };
        Variable {
            id: self.id,
            name: self.name,
            enabled: self.enabled,
            is_secret: self.is_secret,
            value: if self.is_secret { None } else { self.value },
            secret_ref,
            description: self.description,
        }
    }
}

/// Sanitized portable AuthConfig — preserves auth configuration structure while stripping all
/// secret values and OS keyring references (`secret_placeholder: true`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExportAuthConfig {
    None,
    InheritFromCollection,
    ApiKey {
        key_name: String,
        placement: ApiKeyPlacement,
        secret_placeholder: bool,
    },
    Basic {
        username: String,
        secret_placeholder: bool,
    },
    Bearer {
        prefix: Option<String>,
        secret_placeholder: bool,
    },
    JwtBearer {
        algorithm: JwtAlgorithm,
        payload_json: String,
        headers_json: Option<String>,
        secret_is_base64: bool,
        add_to: JwtPlacement,
        header_prefix: String,
        secret_placeholder: bool,
    },
    OAuth1 {
        signature_method: OAuth1SignatureMethod,
        consumer_key: String,
        access_token: Option<String>,
        callback_url: Option<String>,
        realm: Option<String>,
        add_params_to_header: bool,
        secret_placeholder: bool,
    },
    OAuth2 {
        grant_type: OAuth2GrantType,
        auth_url: Option<String>,
        token_url: String,
        client_id: String,
        redirect_uri: Option<String>,
        scopes: Vec<String>,
        use_pkce: bool,
        pkce_method: PkceMethod,
        audience: Option<String>,
        header_prefix: String,
        secret_placeholder: bool,
    },
}

impl ExportAuthConfig {
    pub fn from_domain(auth: &AuthConfig) -> Self {
        match auth {
            AuthConfig::None => Self::None,
            AuthConfig::InheritFromCollection => Self::InheritFromCollection,
            AuthConfig::ApiKey {
                key_name,
                placement,
                ..
            } => Self::ApiKey {
                key_name: key_name.clone(),
                placement: *placement,
                secret_placeholder: true,
            },
            AuthConfig::Basic { username, .. } => Self::Basic {
                username: username.clone(),
                secret_placeholder: true,
            },
            AuthConfig::Bearer { prefix, .. } => Self::Bearer {
                prefix: prefix.clone(),
                secret_placeholder: true,
            },
            AuthConfig::JwtBearer {
                algorithm,
                payload_json,
                headers_json,
                secret_is_base64,
                add_to,
                header_prefix,
                ..
            } => Self::JwtBearer {
                algorithm: *algorithm,
                payload_json: payload_json.clone(),
                headers_json: headers_json.clone(),
                secret_is_base64: *secret_is_base64,
                add_to: *add_to,
                header_prefix: header_prefix.clone(),
                secret_placeholder: true,
            },
            AuthConfig::OAuth1 {
                signature_method,
                consumer_key,
                access_token,
                callback_url,
                realm,
                add_params_to_header,
                ..
            } => Self::OAuth1 {
                signature_method: *signature_method,
                consumer_key: consumer_key.clone(),
                access_token: access_token.clone(),
                callback_url: callback_url.clone(),
                realm: realm.clone(),
                add_params_to_header: *add_params_to_header,
                secret_placeholder: true,
            },
            AuthConfig::OAuth2 {
                grant_type,
                auth_url,
                token_url,
                client_id,
                redirect_uri,
                scopes,
                use_pkce,
                pkce_method,
                audience,
                header_prefix,
                ..
            } => Self::OAuth2 {
                grant_type: *grant_type,
                auth_url: auth_url.clone(),
                token_url: token_url.clone(),
                client_id: client_id.clone(),
                redirect_uri: redirect_uri.clone(),
                scopes: scopes.clone(),
                use_pkce: *use_pkce,
                pkce_method: *pkce_method,
                audience: audience.clone(),
                header_prefix: header_prefix.clone(),
                secret_placeholder: true,
            },
        }
    }

    pub fn into_domain(self, scope: SecretScope, owner_id: &str) -> AuthConfig {
        let mk = |suffix: &str| SecretRef::new(scope, format!("auth:{owner_id}:{suffix}"));
        match self {
            Self::None => AuthConfig::None,
            Self::InheritFromCollection => AuthConfig::InheritFromCollection,
            Self::ApiKey {
                key_name,
                placement,
                ..
            } => AuthConfig::ApiKey {
                key_name,
                placement,
                value_ref: mk("api_key"),
            },
            Self::Basic { username, .. } => AuthConfig::Basic {
                username,
                password_ref: mk("basic_password"),
            },
            Self::Bearer { prefix, .. } => AuthConfig::Bearer {
                token_ref: mk("bearer_token"),
                prefix,
            },
            Self::JwtBearer {
                algorithm,
                payload_json,
                headers_json,
                secret_is_base64,
                add_to,
                header_prefix,
                ..
            } => AuthConfig::JwtBearer {
                algorithm,
                payload_json,
                headers_json,
                secret_or_private_key_ref: mk("jwt_secret"),
                secret_is_base64,
                add_to,
                header_prefix,
            },
            Self::OAuth1 {
                signature_method,
                consumer_key,
                access_token,
                callback_url,
                realm,
                add_params_to_header,
                ..
            } => AuthConfig::OAuth1 {
                signature_method,
                consumer_key,
                consumer_secret_ref: mk("oauth1_consumer_secret"),
                access_token,
                token_secret_ref: Some(mk("oauth1_token_secret")),
                callback_url,
                realm,
                add_params_to_header,
            },
            Self::OAuth2 {
                grant_type,
                auth_url,
                token_url,
                client_id,
                redirect_uri,
                scopes,
                use_pkce,
                pkce_method,
                audience,
                header_prefix,
                ..
            } => AuthConfig::OAuth2 {
                grant_type,
                auth_url,
                token_url,
                client_id,
                client_secret_ref: Some(mk("oauth2_client_secret")),
                redirect_uri,
                scopes,
                use_pkce,
                pkce_method,
                audience,
                token_cache_ref: mk("oauth2_token_cache"),
                header_prefix,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportTlsSettings {
    pub verify_certificates: bool,
    pub custom_ca_pem_path: Option<String>,
    pub client_cert_pem_path: Option<String>,
}

impl From<&TlsSettings> for ExportTlsSettings {
    fn from(t: &TlsSettings) -> Self {
        Self {
            verify_certificates: t.verify_certificates,
            custom_ca_pem_path: t.custom_ca_pem_path.clone(),
            client_cert_pem_path: t.client_cert_pem_path.clone(),
        }
    }
}

impl From<ExportTlsSettings> for TlsSettings {
    fn from(t: ExportTlsSettings) -> Self {
        Self {
            verify_certificates: t.verify_certificates,
            custom_ca_pem_path: t.custom_ca_pem_path,
            client_cert_pem_path: t.client_cert_pem_path,
            client_key_ref: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportProxySettings {
    pub mode: ProxyMode,
    pub url: Option<String>,
    pub no_proxy: Vec<String>,
}

impl From<&ProxySettings> for ExportProxySettings {
    fn from(p: &ProxySettings) -> Self {
        Self {
            mode: p.mode,
            url: p.url.clone(),
            no_proxy: p.no_proxy.clone(),
        }
    }
}

impl From<ExportProxySettings> for ProxySettings {
    fn from(p: ExportProxySettings) -> Self {
        Self {
            mode: p.mode,
            url: p.url,
            auth_ref: None,
            no_proxy: p.no_proxy,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportProjectSettings {
    pub default_headers: Vec<HeaderItem>,
    pub default_timeout_ms: Option<u64>,
    pub follow_redirects: Option<bool>,
    pub max_redirects: Option<u32>,
    pub tls: ExportTlsSettings,
    pub proxy: ExportProxySettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFile {
    pub format_version: u32,
    pub entity_type: EntityKind,
    pub id: ProjectId,
    pub revision: u64,
    pub content_hash: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub updated_by: ClientId,
    pub deleted: bool,
    pub name: String,
    pub description: String,
    pub variables: Vec<ExportVariable>,
    pub settings: ExportProjectSettings,
}

impl ProjectFile {
    pub fn from_domain(project: &Project, content_hash: String) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            entity_type: EntityKind::Project,
            id: project.id,
            revision: project.meta.revision,
            content_hash,
            created_at: project.meta.created_at,
            updated_at: project.meta.updated_at,
            updated_by: project.meta.updated_by,
            deleted: project.meta.deleted,
            name: project.name.clone(),
            description: project.description.clone(),
            variables: project
                .variables
                .iter()
                .map(ExportVariable::from_domain)
                .collect(),
            settings: ExportProjectSettings {
                default_headers: project.settings.default_headers.clone(),
                default_timeout_ms: project.settings.default_timeout_ms,
                follow_redirects: project.settings.follow_redirects,
                max_redirects: project.settings.max_redirects,
                tls: ExportTlsSettings::from(&project.settings.tls),
                proxy: ExportProxySettings::from(&project.settings.proxy),
            },
        }
    }

    pub fn into_domain(self, override_id: Option<ProjectId>) -> Project {
        let id = override_id.unwrap_or(self.id);
        let id_str = id.to_string();
        Project {
            id,
            name: self.name,
            description: self.description,
            variables: self
                .variables
                .into_iter()
                .map(|v| v.into_domain(SecretScope::ProjectVariable, &id_str))
                .collect(),
            settings: ProjectSettings {
                default_headers: self.settings.default_headers,
                default_timeout_ms: self.settings.default_timeout_ms,
                follow_redirects: self.settings.follow_redirects,
                max_redirects: self.settings.max_redirects,
                tls: self.settings.tls.into(),
                proxy: self.settings.proxy.into(),
            },
            meta: EntityMeta {
                revision: self.revision,
                created_at: self.created_at,
                updated_at: self.updated_at,
                updated_by: self.updated_by,
                deleted: self.deleted,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportCollectionSettings {
    pub default_auth: Option<ExportAuthConfig>,
    pub default_headers: Vec<HeaderItem>,
    pub tls_override: Option<ExportTlsSettings>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionFile {
    pub format_version: u32,
    pub entity_type: EntityKind,
    pub id: CollectionId,
    pub project_id: ProjectId,
    pub revision: u64,
    pub content_hash: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub updated_by: ClientId,
    pub deleted: bool,
    pub name: String,
    pub description: String,
    pub sort_order: i64,
    pub variables: Vec<ExportVariable>,
    pub settings: ExportCollectionSettings,
}

impl CollectionFile {
    pub fn from_domain(collection: &Collection, content_hash: String) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            entity_type: EntityKind::Collection,
            id: collection.id,
            project_id: collection.project_id,
            revision: collection.meta.revision,
            content_hash,
            created_at: collection.meta.created_at,
            updated_at: collection.meta.updated_at,
            updated_by: collection.meta.updated_by,
            deleted: collection.meta.deleted,
            name: collection.name.clone(),
            description: collection.description.clone(),
            sort_order: collection.sort_order,
            variables: collection
                .variables
                .iter()
                .map(ExportVariable::from_domain)
                .collect(),
            settings: ExportCollectionSettings {
                default_auth: collection
                    .settings
                    .default_auth
                    .as_ref()
                    .map(ExportAuthConfig::from_domain),
                default_headers: collection.settings.default_headers.clone(),
                tls_override: collection
                    .settings
                    .tls_override
                    .as_ref()
                    .map(ExportTlsSettings::from),
            },
        }
    }

    pub fn into_domain(
        self,
        override_id: Option<CollectionId>,
        override_project_id: Option<ProjectId>,
    ) -> Collection {
        let id = override_id.unwrap_or(self.id);
        let id_str = id.to_string();
        Collection {
            id,
            project_id: override_project_id.unwrap_or(self.project_id),
            name: self.name,
            description: self.description,
            sort_order: self.sort_order,
            variables: self
                .variables
                .into_iter()
                .map(|v| v.into_domain(SecretScope::CollectionVariable, &id_str))
                .collect(),
            settings: CollectionSettings {
                default_auth: self
                    .settings
                    .default_auth
                    .map(|a| a.into_domain(SecretScope::CollectionAuth, &id_str)),
                default_headers: self.settings.default_headers,
                tls_override: self.settings.tls_override.map(Into::into),
            },
            meta: EntityMeta {
                revision: self.revision,
                created_at: self.created_at,
                updated_at: self.updated_at,
                updated_by: self.updated_by,
                deleted: self.deleted,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExportMultipartValue {
    Text { value: String },
    Binary { asset: AssetRef },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportMultipartPart {
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    pub content_type: Option<String>,
    pub value: ExportMultipartValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExportRequestBody {
    None,
    Raw {
        format: RawBodyFormat,
        content: String,
        content_type_override: Option<String>,
    },
    Binary {
        content_type: String,
        asset: AssetRef,
    },
    FormUrlEncoded {
        entries: Vec<KeyValueItem>,
    },
    MultipartFormData {
        parts: Vec<ExportMultipartPart>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportRequestSettings {
    pub timeout_ms: Option<u64>,
    pub follow_redirects: Option<bool>,
    pub max_redirects: Option<u32>,
    pub encode_url: bool,
    pub tls_override: Option<ExportTlsSettings>,
    pub proxy_override: Option<ExportProxySettings>,
}

impl From<&RequestSettings> for ExportRequestSettings {
    fn from(s: &RequestSettings) -> Self {
        Self {
            timeout_ms: s.timeout_ms,
            follow_redirects: s.follow_redirects,
            max_redirects: s.max_redirects,
            encode_url: s.encode_url,
            tls_override: s.tls_override.as_ref().map(ExportTlsSettings::from),
            proxy_override: s.proxy_override.as_ref().map(ExportProxySettings::from),
        }
    }
}

impl From<ExportRequestSettings> for RequestSettings {
    fn from(s: ExportRequestSettings) -> Self {
        Self {
            timeout_ms: s.timeout_ms,
            follow_redirects: s.follow_redirects,
            max_redirects: s.max_redirects,
            encode_url: s.encode_url,
            tls_override: s.tls_override.map(Into::into),
            proxy_override: s.proxy_override.map(Into::into),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestFile {
    pub format_version: u32,
    pub entity_type: EntityKind,
    pub id: RequestId,
    pub project_id: ProjectId,
    pub collection_id: CollectionId,
    pub revision: u64,
    pub content_hash: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub updated_by: ClientId,
    pub deleted: bool,
    pub name: String,
    pub description: String,
    pub sort_order: i64,
    pub method: HttpMethod,
    pub url: String,
    pub query_params: Vec<KeyValueItem>,
    pub headers: Vec<HeaderItem>,
    pub auth: ExportAuthConfig,
    pub body: ExportRequestBody,
    pub settings: ExportRequestSettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponseFile {
    pub format_version: u32,
    pub entity_type: EntityKind,
    pub id: ResponseId,
    pub request_id: RequestId,
    pub project_id: ProjectId,
    pub revision: u64,
    pub status_code: u16,
    pub status_text: String,
    pub http_version: String,
    pub headers: Vec<(String, String)>,
    pub raw_headers: Option<String>,
    pub content_type: Option<String>,
    pub body_size: u64,
    pub body_hash: Option<String>,
    /// Externalized content-addressed binary body under `assets/` (never Base64 in JSON!).
    pub body_asset: Option<AssetRef>,
    pub timing: ResponseTiming,
    pub received_at: DateTime<Utc>,
    pub is_saved_example: bool,
    pub example_name: Option<String>,
    pub sync_enabled: bool,
    pub updated_at: DateTime<Utc>,
    pub updated_by: ClientId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TombstoneFile {
    pub format_version: u32,
    pub entity_type: EntityKind,
    pub entity_id: Uuid,
    pub project_id: Option<ProjectId>,
    pub deleted_at: DateTime<Utc>,
    pub deleted_by: ClientId,
    pub deleted_revision: u64,
}
