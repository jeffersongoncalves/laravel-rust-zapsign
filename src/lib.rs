//! ZapSign (Brazilian e-signature) REST client for Laravel for Rust: documents (direct or from
//! templates, sync or async), extra documents, signers, signature placement, batch signing and
//! cancellation, plus webhook secret verification.

use std::fmt;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::http::client::{self, PendingRequest};
use serde_json::{Map, Value, json};

/// Package config, read from `ZAPSIGN_*` env vars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZapSignConfig {
    /// `ZAPSIGN_TOKEN`.
    pub token: String,
    /// `ZAPSIGN_URL`, default `https://api.zapsign.com.br` (sandbox: `https://sandbox.api.zapsign.com.br`).
    pub url: String,
    /// Shared secret ZapSign sends in [`Self::webhook_header`]. `ZAPSIGN_WEBHOOK_SECRET`.
    pub webhook_secret: Option<String>,
    /// `ZAPSIGN_WEBHOOK_HEADER`, default `X-ZapSign-Secret`.
    pub webhook_header: String,
}

impl Default for ZapSignConfig {
    fn default() -> Self {
        Self {
            token: String::new(),
            url: "https://api.zapsign.com.br".into(),
            webhook_secret: None,
            webhook_header: "X-ZapSign-Secret".into(),
        }
    }
}

/// A failed call.
#[derive(Debug)]
pub enum ZapSignError {
    /// Missing token.
    Config(String),
    /// Non-2xx answer; `body` is the decoded error body.
    Api {
        status: u16,
        message: String,
        body: Value,
    },
    /// HTTP 429; retry after this many seconds (the API allows 500 requests/minute).
    RateLimit {
        retry_after: u64,
    },
    Http(client::Error),
}

impl fmt::Display for ZapSignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(message) => f.write_str(message),
            Self::Api { message, .. } => write!(f, "ZapSign error: {message}"),
            Self::RateLimit { retry_after } => {
                write!(f, "ZapSign rate limit reached, retry in {retry_after}s.")
            }
            Self::Http(error) => write!(f, "ZapSign request failed: {error}"),
        }
    }
}

impl std::error::Error for ZapSignError {}

pub type Result<T> = std::result::Result<T, ZapSignError>;

/// Document status, normalized from ZapSign's English/Portuguese values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pending,
    Signed,
    Refused,
}

impl Status {
    #[must_use]
    pub fn normalize(status: &str) -> Self {
        match status {
            "signed" | "assinado" => Self::Signed,
            "refused" | "recusado" | "rejected" => Self::Refused,
            _ => Self::Pending,
        }
    }
}

/// ZapSign client.
#[derive(Debug, Clone, Default)]
pub struct ZapSign {
    config: ZapSignConfig,
}

#[allow(clippy::missing_errors_doc)]
impl ZapSign {
    #[must_use]
    pub fn new(config: ZapSignConfig) -> Self {
        Self { config }
    }

    fn http(&self) -> Result<PendingRequest> {
        if self.config.token.is_empty() {
            return Err(ZapSignError::Config(
                "ZapSign token is not configured (ZAPSIGN_TOKEN).".into(),
            ));
        }
        Ok(PendingRequest::new()
            .base_url(format!("{}/api/v1", self.config.url.trim_end_matches('/')))
            .token(&self.config.token)
            .accept_json())
    }

    async fn send(request: PendingRequest) -> Result<Value> {
        let response = request.send().await.map_err(ZapSignError::Http)?;
        let status = response.status().as_u16();
        if status == 429 {
            let retry_after = response
                .header("retry-after")
                .and_then(|v| v.parse().ok())
                .filter(|s| *s > 0)
                .unwrap_or(60);
            return Err(ZapSignError::RateLimit { retry_after });
        }
        let body: Value = response.json().unwrap_or(Value::Null);
        if response.failed() {
            let message = ["detail", "message", "error"]
                .iter()
                .find_map(|key| body[key].as_str())
                .map_or_else(
                    || {
                        format!(
                            "ZapSign request failed with status {status}: {}",
                            response.text()
                        )
                    },
                    str::to_owned,
                );
            return Err(ZapSignError::Api {
                status,
                message,
                body,
            });
        }
        Ok(if body.is_null() { json!({}) } else { body })
    }

    pub async fn get(&self, path: &str, query: Map<String, Value>) -> Result<Value> {
        let request = self.http()?.get(path);
        Self::send(if query.is_empty() {
            request
        } else {
            request.query(query)
        })
        .await
    }

    pub async fn post(&self, path: &str, body: Value) -> Result<Value> {
        Self::send(self.http()?.post(path).json(body)).await
    }

    pub async fn delete(&self, path: &str) -> Result<Value> {
        Self::send(self.http()?.delete(path)).await
    }

    /// Create a document from `base64_pdf`/`base64_docx`/`url_pdf` + `signers`.
    pub async fn create_document(&self, data: Value, r#async: bool) -> Result<Value> {
        let path = if r#async { "/docs/async/" } else { "/docs/" };
        self.post(path, data).await
    }

    /// Create a document from a template (`template_id` + `data`).
    pub async fn create_document_from_template(&self, data: Value, r#async: bool) -> Result<Value> {
        let path = if r#async {
            "/models/create-doc/async/"
        } else {
            "/models/create-doc/"
        };
        self.post(path, data).await
    }

    pub async fn add_extra_document(&self, token: &str, data: Value) -> Result<Value> {
        self.post(&format!("/docs/{token}/upload-extra-doc/"), data)
            .await
    }

    pub async fn document(&self, token: &str) -> Result<Value> {
        self.get(&format!("/docs/{token}/"), Map::new()).await
    }

    /// One page of documents; `filters` is merged into the query.
    pub async fn documents(&self, page: u32, filters: Value) -> Result<Value> {
        let mut query = filters.as_object().cloned().unwrap_or_default();
        query.insert("page".into(), json!(page));
        self.get("/docs/", query).await
    }

    pub async fn delete_document(&self, token: &str) -> Result<Value> {
        self.delete(&format!("/docs/{token}/")).await
    }

    /// Refuse (cancel) a document.
    pub async fn cancel_document(
        &self,
        token: &str,
        reason: &str,
        notify_signers: bool,
    ) -> Result<Value> {
        self.post(
            "/refuse/",
            json!({ "doc_token": token, "rejected_reason": reason, "notify_signer": notify_signers }),
        )
        .await
    }

    /// Position signatures/initials (`rubricas`) on the pages.
    pub async fn place_signatures(&self, token: &str, rubricas: Value) -> Result<Value> {
        self.post(
            &format!("/docs/{token}/place-signatures/"),
            json!({ "rubricas": rubricas }),
        )
        .await
    }

    pub async fn signer(&self, token: &str) -> Result<Value> {
        self.get(&format!("/signers/{token}/"), Map::new()).await
    }

    pub async fn add_signer(&self, document_token: &str, data: Value) -> Result<Value> {
        self.post(&format!("/docs/{document_token}/add-signer/"), data)
            .await
    }

    pub async fn update_signer(&self, token: &str, data: Value) -> Result<Value> {
        self.post(&format!("/signers/{token}/"), data).await
    }

    pub async fn delete_signer(&self, token: &str) -> Result<Value> {
        self.delete(&format!("/signer/{token}/remove/")).await
    }

    /// Sign several documents at once as the account user.
    pub async fn sign_in_batch(&self, user_token: &str, signer_tokens: &[&str]) -> Result<Value> {
        self.post(
            "/sign/",
            json!({ "user_token": user_token, "signer_tokens": signer_tokens }),
        )
        .await
    }

    /// Check the webhook header value against the configured secret (constant time).
    #[must_use]
    pub fn verify_webhook(&self, received: &str) -> bool {
        self.config.webhook_secret.as_deref().is_some_and(|secret| {
            !secret.is_empty() && constant_eq(secret.as_bytes(), received.as_bytes())
        })
    }

    /// The header name ZapSign sends the secret in.
    #[must_use]
    pub fn webhook_header(&self) -> &str {
        &self.config.webhook_header
    }
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A decoded webhook payload.
#[derive(Debug, Clone)]
pub struct WebhookEvent(pub Value);

impl WebhookEvent {
    /// Parse a webhook body; `None` without an `event_type`.
    #[must_use]
    pub fn parse(body: &[u8]) -> Option<Self> {
        let payload: Value = serde_json::from_slice(body).ok()?;
        payload["event_type"].is_string().then_some(Self(payload))
    }

    /// e.g. `doc_signed`, `doc_refused`, `doc_deleted`.
    #[must_use]
    pub fn kind(&self) -> &str {
        self.0["event_type"].as_str().unwrap_or_default()
    }

    #[must_use]
    pub fn document_token(&self) -> Option<&str> {
        self.0["token"].as_str()
    }

    #[must_use]
    pub fn status(&self) -> Option<Status> {
        self.0["status"].as_str().map(Status::normalize)
    }
}

/// Reads `ZAPSIGN_*` env vars and registers a shared [`ZapSign`] client.
pub struct ZapSignServiceProvider;

impl ServiceProvider for ZapSignServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        let defaults = ZapSignConfig::default();
        config.set(ZapSignConfig {
            token: env.get("ZAPSIGN_TOKEN").unwrap_or_default(),
            url: env.get("ZAPSIGN_URL").unwrap_or(defaults.url),
            webhook_secret: env
                .get::<String>("ZAPSIGN_WEBHOOK_SECRET")
                .filter(|s| !s.is_empty()),
            webhook_header: env
                .get("ZAPSIGN_WEBHOOK_HEADER")
                .unwrap_or(defaults.webhook_header),
        });
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<ZapSignConfig>().clone();
        app.instance(ZapSign::new(config));
    }
}
