//! Native asynchronous HTTP transport. No request retry or alternate API fallback.
use super::ModelError;
use crate::config::{ApiEndpoint, Config, Connection};
mod body;
mod clients;
pub(crate) use clients::{
    AgentGeneration, ClientSnapshot, EmbeddingSelection, HttpClients, StartupEmbedding,
};
mod deadline;
mod observation;
mod rate_gate;
pub use observation::{ConnectionReuse, HttpObservation, HttpPhase};
pub(crate) use rate_gate::Lease as RateLease;
pub(crate) enum RateAdmission {
    Lease(RateLease),
    QuotaBlocked(crate::shared::usage_limit::UsageLimit),
}
pub(crate) enum RateReservation {
    Ready(RateAdmission),
    Waiting(rate_gate::Waiter),
}
mod response;
use body::read_json;
use deadline::{Deadline, transport_error};

use reqwest::{
    Client, Response,
    header::{HeaderMap, HeaderName, HeaderValue},
};
/// A catalog request that failed, with the HTTP status when a response arrived.
#[derive(Debug)]
pub struct CatalogFailure {
    pub http_status: Option<u16>,
    pub error: ModelError,
}
pub use response::{AttemptFailure, ResponseFacts, ResponseReceived};
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use response::{parse_retry_after, send_event};
use serde_json::{Value, json};
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicUsize, Ordering},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const MAX_EMBEDDING_BYTES: usize = 16 * 1024 * 1024;
const MAX_MODEL_CATALOG_BYTES: usize = 2 * 1024 * 1024;
const MAX_MODEL_CATALOG_ENTRIES: usize = 10_000;
const MAX_MODEL_ID_BYTES: usize = 1024;
/// Bounded, ephemeral observations on the driver's existing event channel.
pub(crate) enum ObservedEvent {
    Received(std::time::Instant),
    Model {
        value: Value,
        public_part: Option<super::PublicItem>,
        received_at: std::time::Instant,
    },
}
enum Events {
    Plain(mpsc::Sender<Value>),
    Observed(mpsc::Sender<ObservedEvent>),
}
impl Events {
    fn received(&self, at: std::time::Instant) {
        if let Self::Observed(sender) = self {
            let _ = sender.try_send(ObservedEvent::Received(at));
        }
    }
}

/// Borrowed state for one HTTP request; no identity or secrets outlive it.
struct RequestContext<'a> {
    cancel: &'a CancellationToken,
    deadline: &'a mut Deadline,
    events: Option<&'a Events>,
    secrets: &'a [String],
}

#[derive(Debug)]
pub struct EmbeddingResponse {
    /// Vectors in the same order as input, independent of provider data order.
    pub vectors: Vec<Vec<f32>>,
    pub dimension: usize,
    pub usage: Option<Value>,
}
struct ClientPool {
    client: Option<Client>,
    generation: u64,
    issued: u64,
}
#[derive(Clone, Copy, Default)]
pub(crate) enum UsageLimitAdmission {
    #[default]
    RespectSaved,
    Scheduled(crate::shared::usage_limit::UsageLimit),
    HumanRetry,
}

impl UsageLimitAdmission {
    fn permits(self, active: crate::shared::usage_limit::UsageLimit) -> bool {
        match self {
            Self::RespectSaved => false,
            Self::HumanRetry => true,
            Self::Scheduled(expected) => {
                active.kind == expected.kind
                    && active.resets_at == expected.resets_at
                    && active.limit_window_minutes == expected.limit_window_minutes
            }
        }
    }
}

#[derive(Clone, Copy)]
struct TimedUsageLimit {
    fact: crate::shared::usage_limit::UsageLimit,
    observed: tokio::time::Instant,
    wait: std::time::Duration,
}
pub(crate) const WIRE_BODY_UNAVAILABLE: &str = "wire_body_unavailable";

#[derive(Clone)]
pub struct HttpModelClient {
    pool: Arc<RwLock<ClientPool>>,
    connection: Connection,
    connection_name: String,
    usage_limit: Arc<std::sync::Mutex<Option<TimedUsageLimit>>>,
    usage_limit_changed: Arc<tokio::sync::Notify>,
    rate_gate: rate_gate::RateGate,
    diagnostics: Arc<std::sync::OnceLock<crate::diagnostics::Diagnostics>>,
}
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct ResolvedOutputLimit {
    pub max_tokens: Option<u64>,
    pub source: Option<shellboy_protocol::history_reply::OutputLimitSource>,
}

pub(crate) fn embedding_request_options(requested_dimensions: Option<usize>) -> serde_json::Value {
    let mut options = json!({"encoding_format":"float"});
    if let Some(dimension) = requested_dimensions {
        options["dimensions"] = json!(dimension);
    }
    options
}

impl HttpModelClient {
    pub(crate) fn resolve_output_limit(
        connection: &Connection,
        thread: Option<u64>,
    ) -> ResolvedOutputLimit {
        use shellboy_protocol::history_reply::OutputLimitSource;
        let limit = thread
            .map(|n| (n, OutputLimitSource::ThreadOverride))
            .or_else(|| {
                connection
                    .max_tokens
                    .map(|n| (n, OutputLimitSource::Connection))
            })
            .or_else(|| {
                (connection.api == crate::config::Api::AnthropicMessages).then_some((
                    crate::config::DEFAULT_MESSAGES_MAX_TOKENS,
                    OutputLimitSource::Default,
                ))
            });
        ResolvedOutputLimit {
            max_tokens: limit.map(|(n, _)| n),
            source: limit.map(|(_, source)| source),
        }
    }

    pub(crate) fn request_output_limit(
        &self,
        request: &Value,
    ) -> Result<ResolvedOutputLimit, ModelError> {
        let thread = request
            .get(crate::model::THREAD_OUTPUT_LIMIT_FIELD)
            .map(|value| {
                value.as_u64().filter(|n| *n > 0).ok_or_else(|| {
                    ModelError::new("protocol", "Thread max_tokens must be a positive integer")
                })
            })
            .transpose()?;
        Ok(Self::resolve_output_limit(&self.connection, thread))
    }

    pub(crate) fn output_limit_connection(&self) -> &str {
        &self.connection_name
    }

    /// The manifest witness belongs to this client's immutable definition.
    pub(crate) fn extra_digest(&self) -> Option<String> {
        self.connection.extra_digest()
    }
    /// Count the actual dialect input, not discarded Responses-only replay items.
    pub(crate) fn input_characters(&self, request: &Value) -> Result<u64, ModelError> {
        if self.connection.api == crate::config::Api::Responses {
            return Ok(request["input"].to_string().chars().count() as u64);
        }
        let (wire, _) = crate::model::dialect::encode_tagged(
            self.connection.api,
            request.clone(),
            self.request_output_limit(request)?.max_tokens,
            None,
            None,
        )?;
        Ok(wire["messages"].to_string().chars().count() as u64)
    }
    pub fn new(connection: Connection) -> Result<Self, ModelError> {
        Self::for_connection("selected", connection)
    }
    pub fn for_connection(name: &str, connection: Connection) -> Result<Self, ModelError> {
        if connection.agent.is_some() {
            return Err(ModelError::new(
                "config_invalid",
                "Agent connection is not a model HTTP connection",
            ));
        }
        let mut config = Config::default();
        config.connections.insert(name.into(), connection.clone());
        config
            .validate()
            .map_err(|e| ModelError::new("config_invalid", e.to_string()))?;
        let client = Self::build_client(&connection)?;
        let rate_gate = rate_gate::RateGate::new(connection.response_retry_max_delay_ms);
        Ok(Self {
            pool: Arc::new(RwLock::new(ClientPool {
                client: Some(client),
                generation: 0,
                issued: 0,
            })),
            connection,
            connection_name: name.into(),
            usage_limit: Arc::new(std::sync::Mutex::new(None)),
            usage_limit_changed: Arc::default(),
            rate_gate,
            diagnostics: Arc::new(std::sync::OnceLock::new()),
        })
    }
    fn blocking_usage_limit(
        &self,
        policy: UsageLimitAdmission,
    ) -> Option<crate::shared::usage_limit::UsageLimit> {
        self.active_usage_limit()
            .filter(|active| !policy.permits(*active))
    }

    pub(crate) fn reserve_rate_admission(
        &self,
        policy: UsageLimitAdmission,
    ) -> Result<RateReservation, ModelError> {
        // Preserve #76: a local quota rejection must not wait behind the gate.
        if let Some(active) = self.blocking_usage_limit(policy) {
            return Ok(RateReservation::Ready(RateAdmission::QuotaBlocked(active)));
        }
        Ok(match self.rate_gate.reserve()? {
            rate_gate::Reservation::Ready(lease) => {
                RateReservation::Ready(RateAdmission::Lease(lease))
            }
            rate_gate::Reservation::Waiting(waiter) => RateReservation::Waiting(waiter),
        })
    }

    pub(crate) async fn resolve_rate_reservation(
        &self,
        reservation: Result<RateReservation, ModelError>,
        cancel: &CancellationToken,
        bypass: UsageLimitAdmission,
    ) -> Result<(RateAdmission, u64), ModelError> {
        match reservation? {
            RateReservation::Ready(lease) => Ok((lease, 0)),
            RateReservation::Waiting(waiter) => {
                let start = tokio::time::Instant::now();
                let admission = self.wait_rate_admission(waiter, cancel, bypass).await?;
                Ok((
                    admission,
                    start.elapsed().as_millis().min(u64::MAX as u128) as u64,
                ))
            }
        }
    }

    async fn wait_rate_admission(
        &self,
        waiter: rate_gate::Waiter,
        cancel: &CancellationToken,
        policy: UsageLimitAdmission,
    ) -> Result<RateAdmission, ModelError> {
        let transport = waiter.wait(cancel);
        tokio::pin!(transport);
        loop {
            let quota_changed = self.usage_limit_changed.notified();
            tokio::pin!(quota_changed);
            quota_changed.as_mut().enable();
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            if let Some(active) = self.blocking_usage_limit(policy) {
                return Ok(RateAdmission::QuotaBlocked(active));
            }
            tokio::select! { biased;
                _ = cancel.cancelled() => return Err(cancelled()),
                _ = &mut quota_changed => {},
                result = &mut transport => {
                    if let Some(active) = self.blocking_usage_limit(policy) {
                        return Ok(RateAdmission::QuotaBlocked(active));
                    }
                    return result.map(RateAdmission::Lease);
                }
            }
        }
    }

    fn observed_usage_limit(&self) -> Option<TimedUsageLimit> {
        let mut slot = self.usage_limit.lock().expect("usage limit lock poisoned");
        if slot
            .as_ref()
            .is_some_and(|timed| timed.observed.elapsed() >= timed.wait)
        {
            *slot = None;
        }
        *slot
    }
    fn active_usage_limit(&self) -> Option<crate::shared::usage_limit::UsageLimit> {
        self.observed_usage_limit().map(|timed| {
            let mut fact = timed.fact;
            fact.locally_blocked = true;
            fact
        })
    }
    fn clear_usage_limit_if(&self, expected: TimedUsageLimit) {
        let mut slot = self.usage_limit.lock().expect("usage limit lock poisoned");
        if slot
            .as_ref()
            .is_some_and(|timed| timed.observed == expected.observed && timed.fact == expected.fact)
        {
            *slot = None;
        }
    }
    fn remember_usage_limit(&self, fact: crate::shared::usage_limit::UsageLimit, replace: bool) {
        let Some(at) = chrono::DateTime::from_timestamp(fact.resets_at, 0) else {
            return;
        };
        let wait = at.signed_duration_since(chrono::Utc::now()).to_std();
        let mut slot = self.usage_limit.lock().expect("usage limit lock poisoned");
        if replace
            || wait.as_ref().is_ok_and(|wait| {
                slot.as_ref()
                    .is_none_or(|old| *wait >= old.wait.saturating_sub(old.observed.elapsed()))
            })
        {
            *slot = wait.ok().map(|wait| TimedUsageLimit {
                fact,
                observed: tokio::time::Instant::now(),
                wait,
            });
            drop(slot);
            self.usage_limit_changed.notify_waiters();
        }
    }
    fn build_client(connection: &Connection) -> Result<Client, ModelError> {
        Client::builder()
            .tls_danger_accept_invalid_certs(!connection.ssl_verify)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(std::time::Duration::from_secs(30))
            .pool_idle_timeout(std::time::Duration::from_secs(45))
            .build()
            .map_err(|_| ModelError::new("transport", "Unable to initialize HTTP client"))
    }
    fn current_pool(&self) -> Option<(Client, u64, ConnectionReuse)> {
        let mut pool = self.pool.write().expect("HTTP pool lock poisoned");
        let client = pool.client.clone()?;
        let reuse = if pool.issued == 0 {
            ConnectionReuse::FreshPool
        } else {
            ConnectionReuse::Unknown
        };
        pool.issued = pool.issued.saturating_add(1);
        Some((client, pool.generation, reuse))
    }
    async fn snapshot_pool(&self) -> Result<(Client, u64, ConnectionReuse), ModelError> {
        if let Some(current) = self.current_pool() {
            return Ok(current);
        }
        let connection = self.connection.clone();
        // Existing admitted requests own these finite construction tasks. Never
        // build the TLS/proxy client synchronously on the async runtime or keep
        // a failed build as a permanent error in the profile's shared pool.
        let replacement = tokio::task::spawn_blocking(move || Self::build_client(&connection))
            .await
            .map_err(|_| ModelError::new("transport", "HTTP client reconstruction task failed"))?;
        self.finish_pool_rebuild(replacement)
    }
    fn finish_pool_rebuild(
        &self,
        replacement: Result<Client, ModelError>,
    ) -> Result<(Client, u64, ConnectionReuse), ModelError> {
        self.install_pool(replacement?);
        self.current_pool().ok_or_else(|| {
            ModelError::new(
                "transport",
                "HTTP client pool retired before request admission; retry explicitly",
            )
        })
    }
    fn install_pool(&self, replacement: Client) {
        let mut pool = self.pool.write().expect("HTTP pool lock poisoned");
        if pool.client.is_none() {
            pool.client = Some(replacement);
            pool.generation = pool.generation.saturating_add(1);
            pool.issued = 0;
        }
    }
    fn retire_pool(&self, generation: u64) {
        let retired = {
            let mut pool = self.pool.write().expect("HTTP pool lock poisoned");
            if pool.generation == generation {
                pool.client.take()
            } else {
                None
            }
        };
        // Drop outside the lock; active request clones keep their own lifetime.
        drop(retired);
    }
    fn retires_response_pool(error: &ModelError, terminal_received: bool) -> bool {
        if error.kind == "cancelled" || matches!(error.status, Some(400..=499)) {
            return false;
        }
        matches!(error.kind.as_str(), "transport" | "timeout")
            || (error.kind == "incomplete" && !terminal_received)
            || matches!(error.status, Some(500..=599))
    }
    /// The stored key (#269), read when a request starts so a new key applies to the
    /// next request. The environment wins, and then the file is not opened.
    async fn stored_key(&self) -> Result<Option<String>, ModelError> {
        let env_supplies = self
            .connection
            .api_key_env
            .as_deref()
            .and_then(|name| std::env::var(name).ok())
            .is_some_and(|value| !value.trim().is_empty());
        let Some(path) = self.connection.credentials_file.as_deref() else {
            return Ok(None);
        };
        if env_supplies
            || !self.connection.stored_key_allowed()
            || !self.connection.stored_keys.contains(&self.connection_name)
        {
            return Ok(None);
        }
        crate::credential_store::read_key(path, &self.connection_name)
            .await
            .map_err(|error| ModelError::new("config_invalid", error.to_string()))
    }
    async fn headers(
        &self,
        shadowed: impl FnMut(&str) -> bool,
    ) -> Result<(HeaderMap, Vec<String>), ModelError> {
        let stored = self.stored_key().await?;
        let credentials = self
            .connection
            .credentials_for_request(|name| std::env::var(name).ok(), stored.as_deref(), shadowed)
            .map_err(|error| {
                let kind = if matches!(error, crate::config::ConfigError::InvalidEnv { .. }) {
                    "config_invalid"
                } else {
                    "config_missing"
                };
                ModelError::new(kind, error.to_string())
            })?;
        let mut headers = HeaderMap::new();
        let mut secrets = Vec::new();
        for (name, value) in credentials.headers() {
            let name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| ModelError::new("config_invalid", "Invalid configured header name"))?;
            let error = || {
                ModelError::new(
                    "config_invalid",
                    format!("headers.{name}: invalid configured header value"),
                )
            };
            let mut header = HeaderValue::from_str(value).map_err(|_| error())?;
            header.set_sensitive(true);
            headers.insert(name, header);
            body::register_secret(&mut secrets, value);
        }
        secrets.push(self.connection.base_url.clone());
        Ok((headers, secrets))
    }
    async fn send(
        &self,
        endpoint: ApiEndpoint,
        method: reqwest::Method,
        request: Option<&Value>,
        cancel: &CancellationToken,
        deadline: &Deadline,
        session_header: Option<&HeaderValue>,
    ) -> Result<(Response, Vec<String>, HttpObservation, u64), ModelError> {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        // The stored-key read is part of the header wait: it obeys cancellation and the deadline.
        let inference = matches!(endpoint, ApiEndpoint::Responses);
        let anthropic_version =
            inference && self.connection.api == crate::config::Api::AnthropicMessages;
        let shadowed = |name: &str| {
            (anthropic_version && name.eq_ignore_ascii_case("anthropic-version"))
                || (inference
                    && session_header.is_some()
                    && self
                        .connection
                        .session_header_names
                        .iter()
                        .any(|configured| configured.eq_ignore_ascii_case(name)))
        };
        let (mut headers, mut secrets) = deadline
            .wait_headers(cancel, self.headers(shadowed))
            .await??;
        if anthropic_version {
            // The API requires this header; Shellboy fixes it and never infers it.
            headers.insert(
                "anthropic-version",
                HeaderValue::from_static(crate::model::dialect::ANTHROPIC_VERSION),
            );
        }
        if matches!(endpoint, ApiEndpoint::Responses) {
            for (name, value) in &self.connection.extra_headers {
                let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
                    ModelError::new("config_invalid", "Invalid configured extra header name")
                })?;
                if let reqwest::header::Entry::Vacant(entry) = headers.entry(name) {
                    let field = format!("extra_headers.{}", entry.key());
                    let value = value
                        .resolve(&field, |name| std::env::var(name).ok())
                        .map_err(|error| ModelError::new("config_missing", error.to_string()))?;
                    let error = || {
                        ModelError::new(
                            "config_invalid",
                            format!("{field}: invalid configured extra header value"),
                        )
                    };
                    if value.len() > crate::config::MAX_EXTRA_HEADER_VALUE_BYTES
                        || !crate::config::valid_header_text(&value)
                    {
                        return Err(error());
                    }
                    let mut header = HeaderValue::from_str(&value).map_err(|_| error())?;
                    header.set_sensitive(true);
                    entry.insert(header);
                    body::register_secret(&mut secrets, &value);
                }
            }
        }
        if matches!(endpoint, ApiEndpoint::Responses)
            && let Some(value) = session_header
        {
            for name in &self.connection.session_header_names {
                let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
                    ModelError::new("config_invalid", "Invalid configured session header name")
                })?;
                headers.insert(name, value.clone());
            }
            if let Ok(value) = value.to_str() {
                secrets.push(value.to_owned());
            }
        }
        let endpoint_kind = endpoint;
        let endpoint = self
            .connection
            .endpoint(endpoint)
            .map_err(|e| ModelError::new("config_invalid", e.to_string()))?;
        let accept = match endpoint_kind {
            ApiEndpoint::Responses => "text/event-stream, application/json",
            ApiEndpoint::Embeddings | ApiEndpoint::Models => "application/json",
        };
        let (client, generation, reuse) = self.snapshot_pool().await?;
        let mut outgoing = client
            .request(method, endpoint)
            .headers(headers)
            .header(reqwest::header::ACCEPT, accept);
        let consumed = Arc::new(AtomicUsize::new(0));
        let mut body_len = 0;
        if let Some(body) = request {
            let bytes = serde_json::to_vec(body)
                .map_err(|_| ModelError::new("input_invalid", "Cannot encode HTTP request"))?;
            body_len = bytes.len();
            let progress = consumed.clone();
            let stream = futures_util::stream::unfold((bytes, 0), move |(bytes, offset)| {
                let progress = progress.clone();
                async move {
                    if offset == bytes.len() {
                        return None;
                    }
                    let end = (offset + 16 * 1024).min(bytes.len());
                    let chunk = bytes[offset..end].to_vec();
                    progress.store(end, Ordering::Relaxed);
                    Some((Ok::<_, std::io::Error>(chunk), (bytes, end)))
                }
            });
            outgoing = outgoing
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .header(reqwest::header::CONTENT_LENGTH, body_len)
                .body(reqwest::Body::wrap_stream(stream));
        }
        let started = std::time::Instant::now();
        let rate_generation = self.rate_gate.generation();
        let mut connection_failed = false;
        let mut network_started = false;
        let outcome = deadline
            .wait_headers(cancel, async {
                network_started = true;
                outgoing.send().await
            })
            .await
            .and_then(|result| {
                result.map_err(|error| {
                    connection_failed = error.is_connect();
                    transport_error(error, "before response headers")
                })
            });
        let consumed_bytes = consumed.load(Ordering::Relaxed);
        let mut observation = HttpObservation {
            network_started,
            phase: if connection_failed || (body_len > 0 && consumed_bytes == 0) {
                HttpPhase::BeforeBodySource
            } else if consumed_bytes < body_len {
                HttpPhase::UploadSourceIncomplete
            } else {
                HttpPhase::AwaitingHeadersDeliveryUnknown
            },
            request_body_bytes: body_len,
            body_source_bytes_consumed: consumed_bytes,
            header_elapsed_ms: None,
            pool_generation: generation,
            connection_reuse: reuse,
        };
        match outcome {
            Ok(response) => {
                if response.status().as_u16() == 429 && !inference {
                    self.rate_gate.throttle(
                        response
                            .headers()
                            .get(reqwest::header::RETRY_AFTER)
                            .and_then(|value| value.to_str().ok())
                            .and_then(response::parse_retry_after),
                        rate_generation,
                    );
                } else if response.status().is_success() {
                    self.rate_gate.probe_succeeded(rate_generation);
                }
                observation.phase = HttpPhase::BodyReceive;
                observation.header_elapsed_ms =
                    Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
                Ok((response, secrets, observation, rate_generation))
            }
            Err(mut error) => {
                error.message.push_str("; ");
                error.message.push_str(observation.hint());
                error.http_observation = Some(Box::new(observation));
                if matches!(endpoint_kind, ApiEndpoint::Responses)
                    && Self::retires_response_pool(&error, false)
                {
                    self.retire_pool(generation);
                }
                Err(error)
            }
        }
    }

    /// Fetch the configured proxy's catalog without embedding a product-specific model list.
    /// The deadline includes both response headers and the complete bounded body.
    pub async fn models(&self, cancel: CancellationToken) -> Result<Vec<String>, ModelError> {
        self.models_with_status(cancel)
            .await
            .map(|(_, models)| models)
            .map_err(|failure| failure.error)
    }
    /// The catalog with the HTTP status that carried it (`connection.test`). A failure
    /// after the response headers (malformed body, no `data`, over a limit) keeps that
    /// status, so `None` means no response arrived.
    pub async fn models_with_status(
        &self,
        cancel: CancellationToken,
    ) -> Result<(u16, Vec<String>), CatalogFailure> {
        let early = |error| CatalogFailure {
            http_status: None,
            error,
        };
        let lease = self.rate_gate.acquire(&cancel).await.map_err(early)?;
        let mut deadline =
            Deadline::new(ApiEndpoint::Models, &self.connection, &self.connection_name)
                .map_err(early)?;
        let mut seen = None;
        self.models_request(&cancel, &mut deadline, &lease, &mut seen)
            .await
            .map_err(|error| CatalogFailure {
                http_status: error.status.or(seen),
                error,
            })
    }
    async fn models_request(
        &self,
        cancel: &CancellationToken,
        deadline: &mut Deadline,
        lease: &rate_gate::Lease,
        seen: &mut Option<u16>,
    ) -> Result<(u16, Vec<String>), ModelError> {
        let (response, secrets, _observation, _) = self
            .send(
                ApiEndpoint::Models,
                reqwest::Method::GET,
                None,
                cancel,
                deadline,
                None,
            )
            .await?;
        deadline.received();
        let status = response.status().as_u16();
        *seen = Some(status);
        if !response.status().is_success() {
            let mut complete = false;
            let error = body::http_error_observed(
                response,
                &mut RequestContext {
                    cancel,
                    deadline,
                    events: None,
                    secrets: &secrets,
                },
                &mut complete,
            )
            .await;
            if complete {
                lease.complete(status);
            }
            return Err(error);
        }
        let raw = read_json(
            response,
            MAX_MODEL_CATALOG_BYTES,
            "Proxy returned malformed model list JSON",
            &mut RequestContext {
                cancel,
                deadline,
                events: None,
                secrets: &secrets,
            },
            None,
        )
        .await?;
        lease.complete(status);
        let raw = raw.into_result()?;
        let data = raw
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| ModelError::new("protocol", "Model list response has no data array"))?;
        if data.len() > MAX_MODEL_CATALOG_ENTRIES {
            return Err(ModelError::new(
                "input_limit",
                "Model list exceeded entry limit",
            ));
        }
        let mut models = Vec::with_capacity(data.len());
        for item in data {
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| {
                    !id.is_empty()
                        && id.len() <= MAX_MODEL_ID_BYTES
                        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
                })
                .ok_or_else(|| {
                    ModelError::new("protocol", "Model list contains an invalid model ID")
                })?;
            models.push(id.to_owned());
        }
        models.sort_unstable();
        models.dedup();
        Ok((status, models))
    }
    pub async fn embeddings(
        &self,
        model: &str,
        input: &[String],
        expected_dimension: Option<usize>,
        requested_dimensions: Option<usize>,
        cancel: CancellationToken,
    ) -> Result<EmbeddingResponse, ModelError> {
        validate_embedding_input(model, input, expected_dimension, requested_dimensions)?;
        let lease = self.acquire_rate(&cancel).await?;
        self.embeddings_admitted(
            model,
            input,
            expected_dimension,
            requested_dimensions,
            cancel,
            lease,
        )
        .await
    }

    pub(crate) async fn acquire_rate(
        &self,
        cancel: &CancellationToken,
    ) -> Result<RateLease, ModelError> {
        self.rate_gate.acquire(cancel).await
    }

    pub(crate) async fn embeddings_admitted(
        &self,
        model: &str,
        input: &[String],
        expected_dimension: Option<usize>,
        requested_dimensions: Option<usize>,
        cancel: CancellationToken,
        lease: RateLease,
    ) -> Result<EmbeddingResponse, ModelError> {
        let with_transport_action = |mut error: ModelError| {
            if let Some(cause) = error.transport_cause {
                error.message.push(' ');
                error.message.push_str(cause.next_action());
            }
            error
        };
        validate_embedding_input(model, input, expected_dimension, requested_dimensions)?;
        let mut deadline = Deadline::new(
            ApiEndpoint::Embeddings,
            &self.connection,
            &self.connection_name,
        )?;
        let mut request = embedding_request_options(requested_dimensions);
        request["model"] = json!(model);
        request["input"] = json!(input);
        let (response, secrets, _observation, _) = self
            .send(
                ApiEndpoint::Embeddings,
                reqwest::Method::POST,
                Some(&request),
                &cancel,
                &deadline,
                None,
            )
            .await
            .map_err(with_transport_action)?;
        deadline.received();
        let status = response.status().as_u16();
        if !response.status().is_success() {
            let mut complete = false;
            let error = body::http_error_observed(
                response,
                &mut RequestContext {
                    cancel: &cancel,
                    deadline: &mut deadline,
                    events: None,
                    secrets: &secrets,
                },
                &mut complete,
            )
            .await;
            if complete {
                lease.complete(status);
            }
            return Err(with_transport_action(error));
        }
        let raw = read_json(
            response,
            MAX_EMBEDDING_BYTES,
            "Malformed embeddings JSON",
            &mut RequestContext {
                cancel: &cancel,
                deadline: &mut deadline,
                events: None,
                secrets: &secrets,
            },
            None,
        )
        .await
        .map_err(with_transport_action)?;
        lease.complete(status);
        let raw = raw.into_result()?;
        let data = raw
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| ModelError::new("protocol", "Embedding response has no data array"))?;
        if data.len() != input.len() {
            return Err(ModelError::new(
                "protocol",
                "Embedding count differs from input count",
            ));
        }
        let mut vectors = vec![None; input.len()];
        let mut dimension = expected_dimension.or(requested_dimensions);
        for item in data {
            let index = item
                .get("index")
                .and_then(Value::as_u64)
                .and_then(|i| usize::try_from(i).ok())
                .filter(|i| *i < input.len())
                .ok_or_else(|| ModelError::new("protocol", "Invalid embedding index"))?;
            if vectors[index].is_some() {
                return Err(ModelError::new("protocol", "Duplicate embedding index"));
            }
            let values = item
                .get("embedding")
                .and_then(Value::as_array)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| ModelError::new("protocol", "Empty or non-array embedding"))?;
            if let Some(expected) = dimension.filter(|expected| *expected != values.len()) {
                return Err(ModelError::new(
                    "dimension_mismatch",
                    format!(
                        "Embedding vector length {} does not match expected dimension {expected}",
                        values.len()
                    ),
                ));
            }
            dimension = Some(values.len());
            let vector = values
                .iter()
                .map(|value| {
                    value
                        .as_f64()
                        .map(|v| v as f32)
                        .filter(|v| v.is_finite())
                        .ok_or_else(|| {
                            ModelError::new(
                                "protocol",
                                "Embedding contains a non-finite or non-numeric value",
                            )
                        })
                })
                .collect::<Result<Vec<_>, _>>()?;
            vectors[index] = Some(unit_normalized(vector)?);
        }
        Ok(EmbeddingResponse {
            vectors: vectors
                .into_iter()
                .map(|v| v.expect("all validated indices present"))
                .collect(),
            dimension: dimension.expect("nonempty validated embeddings"),
            usage: raw.get("usage").cloned(),
        })
    }
}
/// Scale a provider embedding to unit L2 length (#250). This is the single
/// point every embedding passes through (index ingestion, probe, rebuild,
/// query, RAG), so stored and query vectors are comparable by L2 for every
/// model and dimension. Zero or overflowing length is a protocol failure.
pub(crate) fn unit_normalized(mut vector: Vec<f32>) -> Result<Vec<f32>, ModelError> {
    let norm = vector
        .iter()
        .map(|v| f64::from(*v) * f64::from(*v))
        .sum::<f64>()
        .sqrt();
    if !norm.is_finite() || norm <= 0.0 {
        return Err(ModelError::new(
            "protocol",
            "Embedding has zero or non-finite length",
        ));
    }
    for v in &mut vector {
        *v = (f64::from(*v) / norm) as f32;
    }
    if vector.iter().any(|v| !v.is_finite()) {
        return Err(ModelError::new(
            "protocol",
            "Embedding has zero or non-finite length",
        ));
    }
    Ok(vector)
}
fn validate_embedding_input(
    model: &str,
    input: &[String],
    expected: Option<usize>,
    requested: Option<usize>,
) -> Result<(), ModelError> {
    if model.trim().is_empty() || input.is_empty() || expected == Some(0) || requested == Some(0) {
        return Err(ModelError::new(
            "input_invalid",
            "Embedding model/input must be nonempty and dimension positive",
        ));
    }
    if expected.zip(requested).is_some_and(|(a, b)| a != b) {
        return Err(ModelError::new(
            "input_invalid",
            "Requested embedding dimension conflicts with expected dimension",
        ));
    }
    Ok(())
}
fn cancelled() -> ModelError {
    ModelError::new("cancelled", "Model request was cancelled")
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod observation_tests {
    use super::*;

    #[tokio::test]
    async fn connection_setup_failure_does_not_report_a_partial_upload() {
        struct FailingDns;
        impl reqwest::dns::Resolve for FailingDns {
            fn resolve(&self, _: reqwest::dns::Name) -> reqwest::dns::Resolving {
                Box::pin(async {
                    Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into())
                })
            }
        }
        let client = HttpModelClient::for_connection(
            "observed",
            Connection {
                base_url: "http://fixture.invalid/v1".into(),
                ..Default::default()
            },
        )
        .unwrap();
        client.pool.write().unwrap().client = Some(
            reqwest::Client::builder()
                .no_proxy()
                .dns_resolver(Arc::new(FailingDns))
                .build()
                .unwrap(),
        );
        let request = crate::model::response_request(
            "fixture",
            vec![serde_json::json!({"role":"user","content":"synthetic"})],
            None,
            false,
        );
        let failure = crate::test_watchdog::watchdog(
            "connection setup fails before upload",
            client.response(request, CancellationToken::new(), None),
        )
        .await
        .unwrap()
        .unwrap_err();
        let observed = failure.error.http_observation.as_deref().unwrap();
        assert_eq!(observed.phase, HttpPhase::BeforeBodySource);
        assert_eq!(observed.body_source_bytes_consumed, 0);
        assert!(!observed.is_known_upload_incomplete());
        assert!(
            failure
                .error
                .message
                .contains("no partial upload was observed")
        );
    }

    #[test]
    fn retry_after_presence_is_unknown_before_headers() {
        let facts = response::ResponseFacts::default().rate_metadata();
        assert!(facts["status"].is_null());
        assert!(facts["retry_after_present"].is_null());
        assert!(facts["retry_after_ms"].is_null());
    }
    #[test]
    fn retry_after_accepts_seconds_and_http_dates_but_not_arbitrary_headers() {
        use std::time::Duration;
        assert_eq!(parse_retry_after("2"), Some(Duration::from_secs(2)));
        assert_eq!(parse_retry_after("0"), Some(Duration::ZERO));
        assert_eq!(
            parse_retry_after("999999999999999999999999999"),
            Some(Duration::from_secs(u64::MAX))
        );
        assert!(
            parse_retry_after("Fri, 01 Jan 2100 00:00:00 GMT").unwrap() > Duration::from_secs(600)
        );
        assert_eq!(parse_retry_after("600"), Some(Duration::from_secs(600)));
        assert_eq!(parse_retry_after("601"), Some(Duration::from_secs(601)));
        assert_eq!(
            parse_retry_after("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(Duration::ZERO)
        );
        for invalid in ["", "-1", "1.5", "retry soon", "1, 2"] {
            assert_eq!(parse_retry_after(invalid), None, "{invalid}");
        }
    }
    #[tokio::test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies the receive timestamp preserved through a full notification queue"
    )]
    async fn model_event_preserves_receive_time_when_heartbeat_notification_is_full() {
        let (sender, mut receiver) = mpsc::channel(1);
        let events = Events::Observed(sender);
        let before = std::time::Instant::now();
        events.received(before);
        let after = before + std::time::Duration::from_secs(1);
        events.received(after);
        let model = json!({"type":"response.output_text.delta","delta":"ok"});
        let cancel = CancellationToken::new();
        let send = send_event(&events, None, model.clone(), &cancel, after);
        let receive = async {
            assert!(
                matches!(receiver.recv().await, Some(ObservedEvent::Received(at)) if at == before)
            );
            let Some(ObservedEvent::Model {
                value, received_at, ..
            }) = receiver.recv().await
            else {
                panic!("model event lost")
            };
            assert_eq!(value, model);
            assert_eq!(received_at, after);
        };
        let (result, ()) = tokio::join!(send, receive);
        result.unwrap();
    }

    #[tokio::test]
    async fn error_body_bytes_refresh_transport_observation_before_timeout() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
            sync::oneshot,
        };
        crate::test_watchdog::watchdog("src/model/http.rs: error_body_bytes_refresh_transport_observation_before_timeout", async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client = HttpModelClient::for_connection("error_body_fixture", Connection {
                base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
                stream_idle_timeout_ms: 1000,
                ..Default::default()
            }).unwrap();
            let (continue_body, wait_for_body) = oneshot::channel();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.windows(4).any(|part| part == b"\r\n\r\n") {
                    let mut bytes = [0; 1024];
                    let count = stream.read(&mut bytes).await.unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&bytes[..count]);
                }
                stream.write_all(b"HTTP/1.1 503 Fixture\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":").await.unwrap();
                wait_for_body.await.unwrap();
                stream.write_all(b"{").await.unwrap();
                std::future::pending::<()>().await;
            });
            let (send, mut receive) = mpsc::channel(4);
            let response = tokio::spawn(async move {
                client.response_observed(client.prepare_response(json!({"model":"fixture"}), Some("fixture-thread")), CancellationToken::new(), Some(send), UsageLimitAdmission::RespectSaved).await
            });
            // Headers and the first partial error-body bytes are distinct
            // transport facts, even though neither is an assistant delta.
            for _ in 0..2 {
                assert!(matches!(receive.recv().await, Some(ObservedEvent::Received(_))));
            }
            continue_body.send(()).unwrap();
            assert!(matches!(receive.recv().await, Some(ObservedEvent::Received(_))));
            let failure = response.await.unwrap().unwrap_err();
            assert_eq!(failure.error.kind, "timeout");
            assert_eq!(failure.error.status, Some(503));
            assert!(failure.error.message.contains("receiving HTTP error body"));
            assert!(failure.partial_text.is_empty());
            server.abort();
            let _ = server.await;
        }).await.expect("error body receive observations or deadline stalled");
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod pool_generation_tests {
    use super::*;
    #[tokio::test]
    async fn late_old_failure_cannot_retire_new_pool_or_fabricate_reuse() {
        let client = HttpModelClient::new(Connection {
            base_url: "http://127.0.0.1:1/v1".into(),
            ..Default::default()
        })
        .unwrap();
        let (_, old, first) = client.snapshot_pool().await.unwrap();
        assert_eq!(old, 0);
        assert_eq!(first, ConnectionReuse::FreshPool);
        let (_, same, other) = client.snapshot_pool().await.unwrap();
        assert_eq!(same, old);
        assert_eq!(other, ConnectionReuse::Unknown);
        client.retire_pool(old);
        let rebuild_error = client
            .finish_pool_rebuild(Err(ModelError::new(
                "transport",
                "synthetic client construction failure",
            )))
            .unwrap_err();
        assert_eq!(rebuild_error.kind, "transport");
        assert!(
            client.pool.read().unwrap().client.is_none(),
            "failed construction must not cache a permanent Err or restore a retired pool"
        );
        let (_, new, fresh) = client.snapshot_pool().await.unwrap();
        assert_eq!(new, 1);
        assert_eq!(fresh, ConnectionReuse::FreshPool);
        client.retire_pool(old);
        let (_, still_new, unknown) = client.snapshot_pool().await.unwrap();
        assert_eq!(still_new, new);
        assert_eq!(unknown, ConnectionReuse::Unknown);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod unit_normalization_tests {
    use super::unit_normalized;

    fn length(v: &[f32]) -> f64 {
        v.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt()
    }
    fn l2(a: &[f32], b: &[f32]) -> f64 {
        a.iter()
            .zip(b)
            .map(|(x, y)| (f64::from(*x) - f64::from(*y)).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    #[test]
    fn result_has_unit_length_and_is_idempotent() {
        let once = unit_normalized(vec![3.0, 4.0, 12.0]).unwrap();
        assert!((length(&once) - 1.0).abs() < 1e-6);
        let twice = unit_normalized(once.clone()).unwrap();
        for (a, b) in once.iter().zip(&twice) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn already_unit_vector_is_unchanged_within_float_tolerance() {
        let unit = vec![0.6_f32, 0.0, -0.8];
        let out = unit_normalized(unit.clone()).unwrap();
        assert!(l2(&unit, &out) < 1e-6);
    }

    #[test]
    fn zero_and_overflowing_vectors_fail() {
        assert!(unit_normalized(vec![0.0, 0.0]).is_err());
        assert!(unit_normalized(vec![f32::NAN, 1.0]).is_err());
        assert!(unit_normalized(vec![f32::INFINITY, 1.0]).is_err());
    }

    #[test]
    fn ranking_is_invariant_to_vector_length() {
        let query = unit_normalized(vec![1.0, 0.2, 0.0]).unwrap();
        let near = vec![1.0_f32, 0.1, 0.0];
        let far = vec![0.0_f32, 1.0, 1.0];
        // Raw L2 prefers the short `far` vector once `near` is scaled up.
        let big_near: Vec<f32> = near.iter().map(|v| v * 50.0).collect();
        assert!(l2(&query, &far) < l2(&query, &big_near));
        let rank = |a: Vec<f32>, b: Vec<f32>| {
            l2(&query, &unit_normalized(a).unwrap()) < l2(&query, &unit_normalized(b).unwrap())
        };
        assert!(rank(near.clone(), far.clone()));
        assert!(rank(big_near, far.iter().map(|v| v * 0.01).collect()));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod configured_output_limit_tests {
    use super::*;
    use crate::config::Api;
    #[test]
    fn actual_request_producer_maps_configured_limits_without_changing_other_fields() {
        let request = serde_json::json!({"model":"synthetic-model","input":[{"role":"user","content":[{"type":"input_text","text":"synthetic"}]}],"tools":[]});
        for (api, key) in [
            (Api::Responses, "max_output_tokens"),
            (Api::ChatCompletions, "max_completion_tokens"),
            (Api::AnthropicMessages, "max_tokens"),
        ] {
            let make = |limit| {
                {
                    let mut client = HttpModelClient::new(Connection {
                        api,
                        base_url: "https://synthetic.invalid/v1".into(),
                        ..Connection::default()
                    })
                    .unwrap();
                    // Isolate serialization from the parser's independent validation test.
                    client.connection.max_tokens = limit;
                    client
                }
                .wire_request(request.clone(), None)
                .unwrap()
                .0
            };
            let unset = make(None);
            if api == Api::AnthropicMessages {
                assert_eq!(unset[key], 32768);
            } else {
                assert!(unset.get(key).is_none());
            }
            let mut configured = make(Some(1234));
            assert_eq!(configured[key], 1234, "{api:?}");
            if api == Api::AnthropicMessages {
                configured[key] = serde_json::json!(32768);
            } else {
                configured.as_object_mut().unwrap().remove(key);
            }
            assert_eq!(
                configured, unset,
                "only the configured output-limit field may differ for {api:?}"
            );
        }
    }
    #[test]
    fn thread_override_replaces_connection_limit_in_each_native_field() {
        let base = serde_json::json!({"model":"synthetic-model","input":[{"role":"user","content":[{"type":"input_text","text":"synthetic"}]}],"tools":[]});
        for (api, key) in [
            (Api::Responses, "max_output_tokens"),
            (Api::ChatCompletions, "max_completion_tokens"),
            (Api::AnthropicMessages, "max_tokens"),
        ] {
            for connection_limit in [None, Some(1234)] {
                let mut client = HttpModelClient::new(Connection {
                    api,
                    base_url: "https://synthetic.invalid/v1".into(),
                    ..Connection::default()
                })
                .unwrap();
                client.connection.max_tokens = connection_limit;
                let plain = client.wire_request(base.clone(), None).unwrap().0;
                let mut request = base.clone();
                crate::model::apply_thread_max_tokens(&mut request, Some(64000));
                let wire = client.wire_request(request, None).unwrap().0;
                assert_eq!(wire[key], 64000, "{api:?} {connection_limit:?}");
                // The canonical carrier is never sent under a foreign name.
                for other in ["max_output_tokens", "max_completion_tokens", "max_tokens"] {
                    if other != key {
                        assert!(wire.get(other).is_none(), "{api:?} sent {other}");
                    }
                }
                let mut without = wire.clone();
                without[key] = plain.get(key).cloned().unwrap_or_default();
                if plain.get(key).is_none() {
                    without.as_object_mut().unwrap().remove(key);
                }
                assert_eq!(without, plain, "only the limit may differ for {api:?}");
                // No override keeps the connection value exactly.
                let mut request = base.clone();
                crate::model::apply_thread_max_tokens(&mut request, None);
                assert_eq!(client.wire_request(request, None).unwrap().0, plain);
            }
        }
    }
    #[test]
    fn thread_override_collides_with_extra_body_limit_and_rejects_bad_carrier() {
        let base = serde_json::json!({"model":"synthetic","input":[],"tools":[]});
        for (api, key) in [
            (Api::Responses, "max_output_tokens"),
            (Api::ChatCompletions, "max_completion_tokens"),
        ] {
            let mut client = HttpModelClient::new(Connection {
                api,
                base_url: "https://synthetic.invalid/v1".into(),
                ..Connection::default()
            })
            .unwrap();
            // Valid connection: no max_tokens, so extra_body may carry the key.
            client.connection.extra_body = serde_json::json!({key:777})
                .as_object()
                .unwrap()
                .clone()
                .into_iter()
                .collect();
            assert_eq!(client.wire_request(base.clone(), None).unwrap().0[key], 777);
            let mut request = base.clone();
            crate::model::apply_thread_max_tokens(&mut request, Some(64000));
            let error = client.wire_request(request, None).unwrap_err();
            assert_eq!(error.kind, "invalid_config");
            assert!(error.message.contains("Thread"), "{}", error.message);
        }
        let client = HttpModelClient::new(Connection {
            base_url: "https://synthetic.invalid/v1".into(),
            ..Connection::default()
        })
        .unwrap();
        for bad in [
            serde_json::json!(0),
            serde_json::json!(-1),
            serde_json::json!("64"),
            serde_json::json!(1.5),
        ] {
            let mut request = base.clone();
            request[crate::model::THREAD_OUTPUT_LIMIT_FIELD] = bad.clone();
            assert_eq!(
                client.wire_request(request, None).unwrap_err().kind,
                "protocol",
                "{bad}"
            );
        }
    }
    #[test]
    fn config_parser_accepts_positive_limits_for_each_api_and_keeps_unset_optional() {
        for api in ["responses", "chat_completions", "anthropic_messages"] {
            for value in [None, Some(1), Some(1234)] {
                let mut source = format!(
                    "[connections.synthetic]\napi='{api}'\nbase_url='https://synthetic.invalid/v1'\n"
                );
                if let Some(value) = value {
                    source.push_str(&format!("max_tokens={value}\n"));
                }
                let config = crate::config::Config::parse(&source).unwrap();
                assert_eq!(config.connections["synthetic"].max_tokens, value);
            }
        }
    }
    #[test]
    fn mapped_output_limit_collision_is_rejected_without_reserving_other_keys() {
        let request = serde_json::json!({"model":"synthetic","input":[],"tools":[]});
        for (api, name, key, other) in [
            (
                Api::Responses,
                "responses",
                "max_output_tokens",
                "max_completion_tokens",
            ),
            (
                Api::ChatCompletions,
                "chat_completions",
                "max_completion_tokens",
                "max_output_tokens",
            ),
        ] {
            for value in [
                serde_json::json!(1234),
                serde_json::json!(5678),
                serde_json::Value::Null,
            ] {
                let extra = serde_json::json!({key:value.clone()});
                let config = serde_json::json!({"connections":{"synthetic":{"api":name,"base_url":"https://synthetic.invalid/v1","max_tokens":1234,"extra_body":extra}}});
                assert!(
                    serde_json::from_value::<crate::config::Config>(config)
                        .unwrap()
                        .validate()
                        .is_err(),
                    "configured + existing {key} must reject even equal/null"
                );
                let mut client = HttpModelClient::new(Connection {
                    api,
                    base_url: "https://synthetic.invalid/v1".into(),
                    ..Connection::default()
                })
                .unwrap();
                client.connection.max_tokens = Some(1234);
                client.connection.extra_body =
                    extra.as_object().unwrap().clone().into_iter().collect();
                assert!(
                    client.wire_request(request.clone(), None).is_err(),
                    "send guard must reject bypassed invalid config"
                );
                client.connection.max_tokens = None;
                let mut valid = crate::config::Config::default();
                valid
                    .connections
                    .insert("synthetic".into(), client.connection.clone());
                valid.validate().unwrap();
                let wire = client.wire_request(request.clone(), None).unwrap().0;
                assert_eq!(wire[key], value);
                client.connection.max_tokens = Some(1234);
                client.connection.extra_body =
                    serde_json::json!({other:value.clone(),"future":true})
                        .as_object()
                        .unwrap()
                        .clone()
                        .into_iter()
                        .collect();
                let wire = client.wire_request(request.clone(), None).unwrap().0;
                assert_eq!(wire[key], 1234);
                assert_eq!(wire[other], value);
                assert_eq!(wire["future"], true);
                valid
                    .connections
                    .insert("synthetic".into(), client.connection.clone());
                valid.validate().unwrap();
            }
        }
    }
}
