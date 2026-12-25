//! Rust-owned model forwarding. There is no Go client or database connection here.
//!
//! This module does not register public routes or change readiness. Integration
//! must supply real core routing and durable billing adapters before enabling it.
pub(crate) mod cooldown;
mod decode;
pub(crate) mod diagnostics;
mod encode;
mod gemini_schema;
pub(crate) mod honeypot;
pub(crate) mod honeypot_network;
pub(crate) mod input_count;
mod keepalive;
pub(crate) mod legacy_openrouter_usage;
pub(crate) mod native_anthropic;
pub(crate) mod native_gemini;
#[cfg(test)]
mod openrouter_tests;
pub(crate) mod provider_network;
mod reported_tier;
mod request;
pub(crate) mod request_wire;
pub(crate) use reported_tier::warn_openai_reported_tier;
#[cfg(test)]
mod responses_client_tests;
pub(crate) mod responses_ws;
mod schema_order;
mod sse;
#[cfg(test)]
mod standard_only_tests;
#[cfg(test)]
mod tests;
mod types;
pub(crate) mod unique_json;
mod vision;
#[cfg(test)]
mod vision_tests;
#[cfg(test)]
mod zconv_compatibility_tests;
#[cfg(test)]
mod protocol_matrix_tests;
mod zconv_request;
pub(crate) use decode::Decoder as AssistantDecoder;
#[cfg(test)]
pub(crate) use decode::usage as provider_usage;
pub(crate) use decode::usage_with_cache_creation_mode as native_response_usage;
pub(crate) use decode::usage_with_cache_creation_mode as provider_usage_with_cache_creation_mode;
pub(crate) use encode::Encoder as AssistantEncoder;
pub use input_count::CountObservation;
pub use request::{FunctionTool, InputBlock, Message, Request, Role, ToolChoice};
pub(crate) use request::{PromptCacheHint, validate_responses_agent_message};
pub(crate) use sse::Parser as AssistantSseParser;
pub use types::*;
pub use vision::ImageInput;

use axum::{
    body::{Body, Bytes},
    http::{Response, header},
};
use decode::Decoder;
use encode::Encoder;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc, oneshot},
    time::{Instant, timeout, timeout_at},
};
use tokio_stream::Stream;

pub use tokio_util::sync::CancellationToken as Cancellation;

/// Dropping the body stops new attempts and live streams. A dispatched JSON
/// request can still return the only authoritative usage receipt.
pub struct RelayBody {
    receiver: mpsc::Receiver<Result<Bytes, RelayError>>,
    cancel: Cancellation,
}
impl RelayBody {
    pub async fn next_chunk(&mut self) -> Option<Result<Bytes, RelayError>> {
        self.receiver.recv().await
    }
}
impl Stream for RelayBody {
    type Item = Result<Bytes, RelayError>;
    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.get_mut().receiver.poll_recv(cx)
    }
}
impl Drop for RelayBody {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub struct Session {
    pub head: oneshot::Receiver<Result<ResponseHead, RelayError>>,
    pub body: RelayBody,
    pub completion: oneshot::Receiver<Completion>,
    pub cancel: Cancellation,
}
impl Session {
    /// A response helper, not a registered public HTTP endpoint. The integration
    /// layer must retain completion records or otherwise observe reconciliation.
    pub async fn into_http(
        self,
    ) -> Result<(Response<Body>, oneshot::Receiver<Completion>), RelayError> {
        let head = self
            .head
            .await
            .map_err(|_| RelayError::SettlementPending)??;
        let response = Response::builder()
            .status(head.status)
            .header(header::CONTENT_TYPE, head.content_type)
            .header(header::CACHE_CONTROL, "no-store")
            .header("x-accel-buffering", "no")
            .body(Body::from_stream(self.body))
            .map_err(|_| RelayError::Invalid("invalid response head"))?;
        Ok((response, self.completion))
    }
}

struct Registry {
    next: u64,
    draining: bool,
    active: BTreeMap<u64, Cancellation>,
}
struct Inner {
    provider_transport: provider_network::ProviderTransport,
    router: Arc<dyn RouteProvider>,
    billing: Arc<dyn Billing>,
    limits: Limits,
    permits: Arc<Semaphore>,
    registry: Mutex<Registry>,
    changed: Notify,
}
#[derive(Clone)]
pub struct Relay {
    inner: Arc<Inner>,
}
impl Inner {
    async fn note_channel_health(
        &self,
        route: &Route,
        reason: &'static str,
        status: Option<u16>,
        elapsed: std::time::Duration,
        retry_at: Option<std::time::SystemTime>,
    ) {
        // Health metadata cannot cancel delivery of a valid paid response or
        // prevent recording definitive rejection evidence for the charge.
        if !matches!(
            timeout(
                self.limits.hook_timeout,
                self.router.health_failure(
                    route,
                    reason,
                    status,
                    elapsed.as_millis() as u64,
                    retry_at
                )
            )
            .await,
            Ok(Ok(()))
        ) {
            eprintln!("channel health observation unavailable");
        }
    }
}

#[derive(Default)]
struct RejectionObservation {
    keyword_match: bool,
    // A pure error is safe to classify, but only a reviewed route can authorize a replay.
    pure_error_sha256: Option<[u8; 32]>,
}

struct Active {
    inner: Arc<Inner>,
    id: u64,
    _permit: OwnedSemaphorePermit,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.inner
            .registry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .active
            .remove(&self.id);
        self.inner.changed.notify_waiters();
    }
}

/// The WebSocket owner keeps this lease until its last turn has finalized.
pub(crate) struct ResponsesSession {
    active: Active,
    cancel: Cancellation,
}

impl ResponsesSession {
    pub(crate) async fn cancelled(&self) {
        self.cancel.cancelled().await;
    }

    pub(crate) async fn upgrade(
        &self,
        route: &Route,
    ) -> Result<provider_network::ResponsesConnection, RelayError> {
        let inner = &self.active.inner;
        let started = std::time::Instant::now();
        let mut retry_at = None;
        let result = tokio::select! {
            biased;
            () = self.cancelled() => return Err(RelayError::Cancelled),
            result = inner.provider_transport.upgrade_responses(route, &inner.limits, &mut retry_at) => result,
        };
        if retry_at.is_some() {
            inner
                .note_channel_health(route, "http_status", Some(429), started.elapsed(), retry_at)
                .await;
        }
        result
    }
}

impl Relay {
    pub fn new(
        router: Arc<dyn RouteProvider>,
        billing: Arc<dyn Billing>,
        limits: Limits,
    ) -> Result<Self, RelayError> {
        limits.validate()?;
        let provider_transport = provider_network::ProviderTransport::new(limits.max_in_flight);
        Ok(Self {
            inner: Arc::new(Inner {
                provider_transport,
                router,
                billing,
                permits: Arc::new(Semaphore::new(limits.max_in_flight)),
                limits,
                registry: Mutex::new(Registry {
                    next: 0,
                    draining: false,
                    active: BTreeMap::new(),
                }),
                changed: Notify::new(),
            }),
        })
    }
    fn register(&self) -> Result<(Active, Cancellation), RelayError> {
        let permit = self
            .inner
            .permits
            .clone()
            .try_acquire_owned()
            .map_err(|e| match e {
                tokio::sync::TryAcquireError::Closed => RelayError::Draining,
                tokio::sync::TryAcquireError::NoPermits => RelayError::Busy,
            })?;
        let cancel = Cancellation::default();
        let id = {
            let mut registry = self
                .inner
                .registry
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if registry.draining {
                return Err(RelayError::Draining);
            }
            let id = registry.next;
            registry.next = registry.next.checked_add(1).ok_or(RelayError::Busy)?;
            registry.active.insert(id, cancel.clone());
            id
        };
        Ok((
            Active {
                inner: self.inner.clone(),
                id,
                _permit: permit,
            },
            cancel,
        ))
    }

    pub(crate) fn admit_responses_ws(&self) -> Result<ResponsesSession, RelayError> {
        let (active, cancel) = self.register()?;
        Ok(ResponsesSession { active, cancel })
    }

    /// Call Request::parse before this method. No permissive billing adapter is
    /// provided; admission cannot send any upstream bytes before reserve succeeds.
    pub fn start(&self, request: Request, context: RequestContext) -> Result<Session, RelayError> {
        context.validate()?;
        let (active, cancel) = self.register()?;
        let (sender, receiver) = mpsc::channel(self.inner.limits.queue_chunks);
        let (head_tx, head) = oneshot::channel();
        let (done_tx, completion) = oneshot::channel();
        let worker = Worker::new(
            self.inner.clone(),
            request,
            context,
            cancel.clone(),
            sender,
            head_tx,
            done_tx,
        );
        let body = RelayBody {
            receiver,
            cancel: worker.gate.cancel.clone(),
        };
        tokio::spawn(async move {
            let _active = active;
            worker.run().await;
        });
        Ok(Session {
            head,
            body,
            completion,
            cancel,
        })
    }
    pub fn active_requests(&self) -> usize {
        self.inner
            .registry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .active
            .len()
    }
    async fn wait_empty(&self, until: Instant) -> bool {
        loop {
            let changed = self.inner.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if self.active_requests() == 0 {
                return true;
            }
            if timeout_at(until, changed).await.is_err() {
                return self.active_requests() == 0;
            }
        }
    }
    /// Reject new work, let accepted requests finish, then cancel remaining
    /// upstreams. Never abort a finalizer. `remaining` must be checked by shutdown.
    pub async fn drain(&self, grace: Duration) -> DrainReport {
        {
            let mut registry = self
                .inner
                .registry
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            registry.draining = true;
            self.inner.permits.close();
        }
        if self
            .wait_empty(Instant::now() + grace.min(Duration::from_secs(86_400)))
            .await
        {
            return DrainReport {
                cancelled: 0,
                remaining: 0,
            };
        }
        let cancelled = {
            let registry = self
                .inner
                .registry
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for c in registry.active.values() {
                c.cancel();
            }
            registry.active.len()
        };
        self.wait_empty(
            Instant::now() + self.inner.limits.hook_timeout * 2 + Duration::from_secs(1),
        )
        .await;
        DrainReport {
            cancelled,
            remaining: self.active_requests(),
        }
    }
}

/// Limit time without actual model output, even if upstream sends heartbeats.
pub(crate) struct StreamProgress {
    window: Duration,
    deadline: Instant,
}
impl StreamProgress {
    pub(crate) fn new(read_timeout: Duration) -> Self {
        let window = read_timeout.saturating_mul(3);
        Self {
            window,
            deadline: Instant::now() + window,
        }
    }
    pub(crate) fn remaining(&self) -> Result<Duration, RelayError> {
        self.remaining_at(Instant::now())
    }
    fn remaining_at(&self, now: Instant) -> Result<Duration, RelayError> {
        let remaining = self.deadline.saturating_duration_since(now);
        if remaining.is_zero() {
            Err(RelayError::Timeout(Phase::Read))
        } else {
            Ok(remaining)
        }
    }
    pub(crate) fn observe(&mut self) {
        self.observe_at(Instant::now());
    }
    fn observe_at(&mut self, now: Instant) {
        self.deadline = now + self.window;
    }
}
fn stream_event_progress(event: &Event) -> bool {
    match event {
        Event::Delta { text, .. } | Event::ResponsesToolSnapshot { text, .. } => !text.is_empty(),
        Event::Signature { value, .. } => !value.is_empty(),
        Event::Images(images) => !images.is_empty(),
        Event::Finish(_) | Event::Done => true,
        _ => false,
    }
}

#[cfg(test)]
mod stream_progress_tests {
    use super::*;

    #[test]
    fn metadata_does_not_extend_deadline_but_output_does() {
        let mut progress = StreamProgress::new(Duration::from_secs(10));
        let start = progress.deadline - progress.window;
        assert!(!stream_event_progress(&Event::Usage(Usage::default())));
        assert!(!stream_event_progress(&Event::Delta {
            index: 0,
            text: String::new()
        }));
        assert!(
            progress
                .remaining_at(start + Duration::from_secs(29))
                .is_ok()
        );
        assert!(matches!(
            progress.remaining_at(start + Duration::from_secs(30)),
            Err(RelayError::Timeout(Phase::Read))
        ));
        assert!(stream_event_progress(&Event::Delta {
            index: 0,
            text: "thinking".into()
        }));
        progress.observe_at(start + Duration::from_secs(29));
        assert!(
            progress
                .remaining_at(start + Duration::from_secs(58))
                .is_ok()
        );
        assert!(
            progress
                .remaining_at(start + Duration::from_secs(59))
                .is_err()
        );
    }
}

struct Gate {
    cancel: Cancellation,
    deadline: Instant,
}
impl Gate {
    async fn run<T, F>(&self, duration: Duration, phase: Phase, future: F) -> Result<T, RelayError>
    where
        F: Future<Output = Result<T, RelayError>>,
    {
        if self.cancel.is_cancelled() {
            return Err(RelayError::Cancelled);
        }
        if Instant::now() >= self.deadline {
            return Err(RelayError::Timeout(Phase::Total));
        }
        let end = self.deadline.min(Instant::now() + duration);
        let timeout_phase = if end == self.deadline {
            Phase::Total
        } else {
            phase
        };
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(RelayError::Cancelled),
            result = timeout_at(end,future) => result.unwrap_or(Err(RelayError::Timeout(timeout_phase))),
        }
    }
}
struct Worker {
    inner: Arc<Inner>,
    request: Request,
    context: RequestContext,
    gate: Gate,
    receipt_cancel: Cancellation,
    sender: mpsc::Sender<Result<Bytes, RelayError>>,
    head: keepalive::ResponseHeadSlot,
    keepalive: Option<keepalive::KeepAlive>,
    done: oneshot::Sender<Completion>,
    encoder: Encoder,
    reservation: Option<Reservation>,
    reserve_ambiguous: bool,
    report: Report,
    terminal: Vec<Vec<u8>>,
    checkpoint_sequence: u64,
    started: Instant,
}

mod rejection;
use rejection::{field_diagnostic, rejection_kind};

pub(crate) fn has_media_type(headers: &reqwest::header::HeaderMap, expected: &str) -> bool {
    let mut values = headers.get_all(header::CONTENT_TYPE).iter();
    values
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case(expected))
        && values.next().is_none()
}

pub(crate) fn identity_encoding_only(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get_all(header::CONTENT_ENCODING)
        .iter()
        .all(|value| value.as_bytes() == b"identity")
}

fn upstream_body_limit(
    headers: &reqwest::header::HeaderMap,
    length: Option<u64>,
    stream: bool,
    limits: &Limits,
) -> Result<usize, RelayError> {
    let (expected, cap) = if stream {
        ("text/event-stream", limits.upstream_bytes)
    } else {
        ("application/json", limits.output_bytes)
    };
    if !has_media_type(headers, expected) {
        return Err(RelayError::Protocol("unexpected upstream content type"));
    }
    if !identity_encoding_only(headers) {
        return Err(RelayError::Protocol(
            "compressed upstream bodies are disabled",
        ));
    }
    if length.is_some_and(|n| n > cap as u64) {
        return Err(RelayError::Limit("upstream body"));
    }
    Ok(cap)
}

pub(crate) fn valid_upstream_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte))
}

pub(crate) fn upstream_request_id(
    headers: &reqwest::header::HeaderMap,
    credential: &str,
) -> Option<String> {
    let credential = credential.strip_prefix("Bearer ").unwrap_or(credential);
    [
        "x-request-id",
        "request-id",
        "x-goog-request-id",
        "x-amzn-requestid",
        "x-oneapi-request-id",
    ]
    .into_iter()
    .find_map(|name| {
        let mut values = headers.get_all(name).iter();
        let value = values.next()?.to_str().ok()?;
        (values.next().is_none() && valid_upstream_request_id(value) && !value.contains(credential))
            .then(|| value.to_owned())
    })
}

impl Worker {
    fn new(
        inner: Arc<Inner>,
        request: Request,
        context: RequestContext,
        cancel: Cancellation,
        sender: mpsc::Sender<Result<Bytes, RelayError>>,
        head: oneshot::Sender<Result<ResponseHead, RelayError>>,
        done: oneshot::Sender<Completion>,
    ) -> Self {
        let report = Report {
            request_id: context.request_id.clone(),
            is_stream: request.stream,
            route_id: None,
            price_version: None,
            outcome: Outcome::Failed,
            usage: Usage::default(),
            finish_reason: None,
            provider_complete: false,
            upstream_attempted: false,
            delivery: crate::routing::DeliveryState::NotSent,
            stream_frame: None,
            rejection_receipt_sha256: None,
            attempts: 0,
            upstream_status: None,
            upstream_request_id: None,
            upstream_bytes: 0,
            emitted_bytes: 0,
            timings: RelayTimings::default(),
        };
        let encoder = Encoder::new(&request, &context.request_id, &inner.limits);
        let deadline = Instant::now() + inner.limits.total_timeout;
        // An explicit cancel or shutdown always stops both tokens. A dropped
        // non-stream client only cancels admission, retries and delivery.
        let downstream = if request.stream {
            cancel.clone()
        } else {
            cancel.child_token()
        };
        Self {
            inner,
            request,
            context,
            gate: Gate {
                cancel: downstream,
                deadline,
            },
            receipt_cancel: cancel,
            sender,
            head: Arc::new(Mutex::new(Some(head))),
            keepalive: None,
            done,
            encoder,
            reservation: None,
            reserve_ambiguous: false,
            report,
            terminal: Vec::new(),
            checkpoint_sequence: 0,
            started: Instant::now(),
        }
    }
    // Use only for the current provider exchange. Preserve its original
    // deadline and read limits, never start another POST through this gate.
    fn receipt_gate(&self) -> Gate {
        Gate {
            cancel: self.receipt_cancel.clone(),
            deadline: self.gate.deadline,
        }
    }
    fn send_head(&mut self) -> Result<(), RelayError> {
        let content_type = if self.request.stream {
            keepalive::STREAM_CONTENT_TYPE
        } else {
            "application/json"
        };
        let mut guard = self
            .head
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(head) = guard.take() {
            head.send(Ok(ResponseHead {
                status: 200,
                content_type,
            }))
            .map_err(|_| RelayError::Cancelled)?;
        }
        Ok(())
    }
    fn sse_interval(&self) -> Option<Duration> {
        if self.request.has_sse_policy {
            self.request.sse_ping
        } else {
            (self.request.client == ClientProtocol::Anthropic)
                .then_some(self.inner.limits.ping_interval)
        }
    }
    fn arm_anthropic_keepalive(&mut self) {
        if self.request.stream
            && let Some(interval) = self.sse_interval()
        {
            self.keepalive = Some(keepalive::KeepAlive::spawn(
                interval,
                self.inner.limits.write_timeout,
                self.inner.limits.chunk_bytes,
                self.gate.cancel.clone(),
                Arc::clone(&self.head),
                self.sender.clone(),
            ));
        }
    }
    async fn stop_keepalive(&mut self) -> Result<(), RelayError> {
        let Some(keepalive) = self.keepalive.take() else {
            return Ok(());
        };
        let done = keepalive.finish().await;
        self.report.emitted_bytes = self.report.emitted_bytes.saturating_add(done.emitted_bytes);
        match done.error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
    /// Wait for the next upstream chunk. Anthropic streams emit an SSE comment
    /// when the upstream stays idle, without extending the read deadline and
    /// without cancelling the in-flight read.
    async fn next_anthropic_chunk(
        &mut self,
        response: &mut reqwest::Response,
        read_timeout: Duration,
    ) -> Result<Option<Bytes>, RelayError> {
        let read_deadline = Instant::now() + read_timeout;
        let interval = self.sse_interval().expect("called for configured SSE");
        let mut next_ping = Instant::now() + interval;
        let chunk = sse::read_chunk(response);
        tokio::pin!(chunk);
        loop {
            let end = self.gate.deadline.min(read_deadline);
            enum Wake {
                Cancel,
                Deadline,
                Chunk(Result<Option<Bytes>, RelayError>),
                Ping,
            }
            let wake = tokio::select! {
                biased;
                _ = self.gate.cancel.cancelled() => Wake::Cancel,
                _ = tokio::time::sleep_until(end) => Wake::Deadline,
                result = &mut chunk => Wake::Chunk(result),
                _ = tokio::time::sleep_until(next_ping) => Wake::Ping,
            };
            match wake {
                Wake::Cancel => return Err(RelayError::Cancelled),
                Wake::Deadline => {
                    return Err(RelayError::Timeout(
                        if Instant::now() >= self.gate.deadline {
                            Phase::Total
                        } else {
                            Phase::Read
                        },
                    ));
                }
                Wake::Chunk(result) => return result,
                Wake::Ping => {
                    self.write(keepalive::FRAME).await?;
                    next_ping = Instant::now() + interval;
                }
            }
        }
    }
    async fn write(&mut self, bytes: &[u8]) -> Result<(), RelayError> {
        for chunk in bytes.chunks(self.inner.limits.chunk_bytes) {
            self.gate
                .run(self.inner.limits.write_timeout, Phase::Write, async {
                    self.sender
                        .send(Ok(Bytes::copy_from_slice(chunk)))
                        .await
                        .map_err(|_| RelayError::Cancelled)
                })
                .await?;
            self.report.emitted_bytes = self.report.emitted_bytes.saturating_add(chunk.len());
            self.report.delivery = crate::routing::DeliveryState::ResponseStarted;
        }
        Ok(())
    }
    async fn events(&mut self, events: Vec<Event>) -> Result<(), RelayError> {
        if self.request.stream
            && self.report.timings.first_output_us.is_none()
            && events.iter().any(|event| {
                matches!(event, Event::Delta { text, .. } if !text.is_empty())
                    || matches!(event, Event::Images(images) if !images.is_empty())
            })
        {
            self.report.timings.first_output_us =
                u64::try_from(self.started.elapsed().as_micros()).ok();
        }
        let observation = events
            .iter()
            .any(|event| matches!(event, Event::Usage(_) | Event::Done));
        let terminal_observed = events.iter().any(|event| matches!(event, Event::Done));
        let mut packets = Vec::new();
        // Fully apply a validated frame before waiting for the downstream. A
        // frame can contain content followed by authoritative usage; losing the
        // client during its first packet must not discard the already decoded
        // usage or protocol terminal boundary.
        self.encoder.prepare_frame(&events)?;
        for event in events {
            packets.extend(self.encoder.consume(event)?);
        }
        if terminal_observed {
            // Validate complete blocks and tool JSON, and encode the exact
            // terminal bytes ONCE, before treating Done as authoritative. An
            // invalid tool response must remain uncertain rather than charging
            // Completed simply because the provider sent a terminator.
            self.terminal = self.encoder.terminal()?;
            self.report.provider_complete = true;
        }
        if self.request.stream {
            for packet in &packets {
                self.checkpoint(packet, terminal_observed).await?;
            }
            if observation {
                self.checkpoint(&[], terminal_observed).await?;
            }
            if terminal_observed {
                for packet in self.terminal.clone() {
                    self.checkpoint(&packet, true).await?;
                }
            }
        } else if terminal_observed {
            // A validated non-stream terminal is also durable recovery
            // authority. Zero packet bytes do not claim client delivery.
            self.checkpoint(&[], true).await?;
        }
        for packet in packets {
            self.write(&packet).await?;
        }
        Ok(())
    }
    async fn checkpoint(
        &mut self,
        packet: &[u8],
        terminal_observed: bool,
    ) -> Result<(), RelayError> {
        self.checkpoint_sequence = self
            .checkpoint_sequence
            .checked_add(1)
            .filter(|v| *v <= 65_536)
            .ok_or(RelayError::Limit("output checkpoints"))?;
        let evidence = OutputCheckpoint {
            sequence: self.checkpoint_sequence,
            packet_sha256: Sha256::digest(packet).into(),
            packet_bytes: packet.len(),
            usage: self.encoder.usage(),
            terminal_observed,
        };
        let reservation = self
            .reservation
            .as_ref()
            .ok_or(RelayError::SettlementPending)?;
        // Do not let disconnect abort a money/evidence commit. On timeout its
        // result is unknown, no corresponding output is exposed, and the hold
        // stays available for reconciliation.
        timeout(
            self.inner.limits.hook_timeout,
            self.inner.billing.checkpoint(reservation, &evidence),
        )
        .await
        .map_err(|_| RelayError::SettlementPending)??;
        Ok(())
    }
    fn count_input(&mut self, chunk: &Bytes) -> Result<(), RelayError> {
        if chunk.len() > self.inner.limits.transport_chunk_bytes {
            return Err(RelayError::Limit("transport chunk"));
        }
        self.report.upstream_bytes = self
            .report
            .upstream_bytes
            .checked_add(chunk.len())
            .ok_or(RelayError::Limit("upstream bytes"))?;
        if self.report.upstream_bytes > self.inner.limits.upstream_bytes {
            return Err(RelayError::Limit("upstream bytes"));
        }
        Ok(())
    }
    async fn open(&mut self, route: &Route, body: Bytes) -> Result<reqwest::Response, RelayError> {
        loop {
            if self.gate.cancel.is_cancelled() {
                return Err(RelayError::Cancelled);
            }
            if Instant::now() >= self.gate.deadline {
                return Err(RelayError::Timeout(Phase::Total));
            }
            if !route.is_available() {
                return Err(RelayError::RouteUnavailable);
            }
            let connection = self
                .gate
                .run(
                    self.inner.limits.header_timeout,
                    Phase::Connect,
                    self.inner
                        .provider_transport
                        .prepare(&route.endpoint, &self.inner.limits),
                )
                .await?;
            // DNS/policy failure cannot claim a dispatched request. Recheck the
            // route after the await so revocation during resolution fails closed.
            if !route.is_available() {
                return Err(RelayError::RouteUnavailable);
            }
            if self.gate.cancel.is_cancelled() {
                return Err(RelayError::Cancelled);
            }
            self.report.attempts += 1;
            self.report.upstream_attempted = true;
            self.report.delivery = crate::routing::DeliveryState::PossiblyAccepted;
            let request = connection
                .client()
                .post(route.endpoint.clone())
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCEPT_ENCODING, "identity")
                .header(
                    header::ACCEPT,
                    if self.request.stream {
                        "text/event-stream"
                    } else {
                        "application/json"
                    },
                )
                .body(body.clone());
            let mut request = request;
            if let Some(overrides) = &route.overrides {
                for (name, value) in &overrides.headers {
                    // Anthropic protocol headers are composed once with the route's speed opt-in.
                    if !matches!(name.as_str(), "anthropic-version" | "anthropic-beta") {
                        request = request.header(name.as_str(), value.as_str());
                    }
                }
            }
            let request = match route.protocol {
                UpstreamProtocol::Chat | UpstreamProtocol::Responses => {
                    request.header(header::AUTHORIZATION, route.credential.clone())
                }
                UpstreamProtocol::Anthropic => route.anthropic_auth_with_betas(
                    request,
                    self.request.anthropic_control_betas.as_deref(),
                )?,
                UpstreamProtocol::Gemini => {
                    request.header("x-goog-api-key", route.credential.clone())
                }
            };
            // A provider may wait until generation finishes before sending
            // headers. For longer streaming targets, allow the same bounded
            // budget for a slow first response. Body-idle limits still apply.
            let generation_timeout = self.gate.deadline.saturating_duration_since(self.started);
            let header_timeout =
                if !self.request.stream || generation_timeout > self.inner.limits.total_timeout {
                    generation_timeout
                } else {
                    self.inner.limits.header_timeout
                };
            let result = self
                .receipt_gate()
                .run(header_timeout, Phase::Headers, async {
                    Ok(request.send().await)
                })
                .await?;
            match result {
                Ok(response) => {
                    if !connection.matches_peer(response.remote_addr()) {
                        return Err(RelayError::UpstreamConnection);
                    }
                    return Ok(response);
                }
                Err(e) if e.is_connect() => {
                    // reqwest's typed connector error is raised before an HTTP
                    // request can be transmitted. Timeouts after this boundary
                    // remain PossiblyAccepted, even if their text says connect.
                    self.report.delivery = crate::routing::DeliveryState::NotSent;
                    if self.report.attempts > self.inner.limits.connect_retries {
                        return Err(RelayError::UpstreamConnection);
                    }
                    self.gate
                        .run(self.inner.limits.header_timeout, Phase::Connect, async {
                            tokio::time::sleep(self.inner.limits.retry_backoff).await;
                            Ok(())
                        })
                        .await?;
                }
                Err(e) if e.is_timeout() => return Err(RelayError::Timeout(Phase::Connect)),
                Err(_) => return Err(RelayError::UpstreamConnection),
            }
        }
    }
    fn record_rejection_observation(
        &self,
        route: &Route,
        status: u16,
        kind: &'static str,
        reviewed: bool,
        verified: bool,
    ) {
        eprintln!(
            "core_model_upstream_rejection request_id={} upstream_id={:?} upstream_status={} kind={} contract_reviewed={} rejection_verified={}",
            self.report.request_id,
            route
                .model_attempt
                .as_ref()
                .map(|attempt| attempt.upstream_id()),
            status,
            kind,
            reviewed,
            verified,
        );
    }

    async fn observe_rejection(
        &mut self,
        route: &Route,
        response: &mut reqwest::Response,
    ) -> Result<RejectionObservation, RelayError> {
        let status = response.status().as_u16();
        let rejection_status = route.pre_acceptance_rejection_statuses.contains(&status);
        let keywords = route
            .model_attempt
            .as_ref()
            .and_then(|a| a.reliability())
            .filter(|p| p.auto_disable)
            .map(|p| p.disable_keywords.as_slice())
            .unwrap_or_default();
        if !(400..600).contains(&status) && !rejection_status && keywords.is_empty() {
            return Ok(RejectionObservation::default());
        }
        let limit = self.inner.limits.event_bytes.min(65_536);
        let skipped = if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            Some("body_too_large")
        } else if !identity_encoding_only(response.headers()) {
            Some("unsupported_content_encoding")
        } else {
            None
        };
        if let Some(kind) = skipped {
            self.record_rejection_observation(route, status, kind, rejection_status, false);
            return Ok(RejectionObservation::default());
        }
        // A known HTTP error needs only a short, whole-body diagnostic budget.
        let diagnostic_budget = self.inner.limits.read_timeout.min(Duration::from_secs(1));
        let diagnostic_gate = self.receipt_gate();
        let read_body = async {
            let mut data = Vec::new();
            loop {
                let next = diagnostic_gate
                    .run(self.inner.limits.read_timeout, Phase::Read, async {
                        response
                            .chunk()
                            .await
                            .map_err(|_| RelayError::UpstreamConnection)
                    })
                    .await?;
                let Some(chunk) = next else {
                    return Ok(Some(data));
                };
                if data
                    .len()
                    .checked_add(chunk.len())
                    .is_none_or(|size| size > limit)
                {
                    return Ok(None);
                }
                self.count_input(&chunk)?;
                data.extend_from_slice(&chunk);
            }
        };
        let observed = diagnostic_gate
            .run(diagnostic_budget, Phase::Read, read_body)
            .await;
        let data = match observed {
            Ok(Some(data)) => data,
            Ok(None) => {
                self.record_rejection_observation(
                    route,
                    status,
                    "body_too_large",
                    rejection_status,
                    false,
                );
                return Ok(RejectionObservation::default());
            }
            Err(error) => {
                let kind = match &error {
                    RelayError::Timeout(Phase::Read) => "body_timeout",
                    RelayError::UpstreamConnection => "body_incomplete",
                    RelayError::Limit(_) => "body_too_large",
                    _ => return Err(error),
                };
                self.record_rejection_observation(route, status, kind, rejection_status, false);
                // An incomplete diagnostic body cannot replace the HTTP status
                // or prove non-acceptance. Cancellation and the total deadline
                // have already propagated through the unmatched-error branch.
                return Ok(RejectionObservation::default());
            }
        };
        if matches!(status, 400 | 422) {
            let diagnostic = field_diagnostic(&data);
            eprintln!(
                "core_model_upstream_field request_id={} upstream_id={:?} protocol={:?} upstream_status={} category={} field={} detail={} source={}",
                self.report.request_id,
                route
                    .model_attempt
                    .as_ref()
                    .map(|attempt| attempt.upstream_id()),
                route.protocol,
                status,
                diagnostic.category,
                diagnostic.field,
                diagnostic.detail,
                diagnostic.source,
            );
        }
        let kind = rejection_kind(route.protocol, &data);
        let pure_error_sha256 = kind.map(|_| Sha256::digest(&data).into());
        let verified = rejection_status && pure_error_sha256.is_some();
        if verified {
            self.report.delivery = crate::routing::DeliveryState::Rejected;
            self.report.rejection_receipt_sha256 = pure_error_sha256;
        }
        self.record_rejection_observation(
            route,
            status,
            kind.unwrap_or("unrecognized_envelope"),
            rejection_status,
            verified,
        );
        Ok(RejectionObservation {
            keyword_match: crate::routing::RoutingReliability::matches_error(keywords, &data),
            pure_error_sha256,
        })
    }

    async fn execute(&mut self) -> Result<(), RelayError> {
        // Cover routing, reservation and connect retries. Business writes join
        // this task first so a comment cannot race the response head or a frame.
        self.arm_anthropic_keepalive();
        let mut route = self
            .gate
            .run(
                self.inner.limits.hook_timeout,
                Phase::Route,
                self.inner.router.select(&self.context, &self.request),
            )
            .await?;
        self.report.route_id = Some(route.id.clone());
        self.report.price_version = Some(route.price_version);
        if matches!(
            route.count_plan,
            input_count::CountPlan::OpenAiResponsesExactV1(_)
        ) {
            self.request.validate_exact_input_count()?;
        }
        let mut body = Bytes::from(self.request.upstream_body(&route)?);
        if body.len() > self.inner.limits.request_bytes {
            return Err(RelayError::Limit("encoded request"));
        }
        // @context-fold begin prepare-reservation-count
        let counted = input_count::execute(
            &route,
            &body,
            &self.inner.limits,
            &self.inner.provider_transport,
            &self.gate,
        )
        .await?;
        // @context-fold end prepare-reservation-count
        // Do not cancel a reserve future just because the client disconnected:
        // first obtain its committed handle, then finalize without sending HTTP.
        self.reserve_ambiguous = true;
        let reservation = timeout(
            self.inner.limits.hook_timeout,
            self.inner.billing.reserve_prepared(
                &self.context,
                &route,
                &self.request,
                &body,
                counted.as_ref(),
            ),
        )
        .await
        .map_err(|_| RelayError::Timeout(Phase::Reserve))??;
        self.reservation = Some(reservation);
        self.reserve_ambiguous = false;
        let mut response = loop {
            // Apply the selected target's bounded budget from the original
            // admission time, including when a safe retry selects another target.
            self.gate.deadline = self.started
                + self.inner.limits.generation_timeout(
                    route
                        .model_attempt
                        .as_ref()
                        .map(|attempt| attempt.timeout_ms()),
                );
            self.report.route_id = Some(route.id.clone());
            self.report.price_version = Some(route.price_version);
            self.report.delivery = crate::routing::DeliveryState::NotSent;
            self.report.rejection_receipt_sha256 = None;
            self.report.upstream_status = None;
            self.report.upstream_request_id = None;
            self.gate
                .run(
                    self.inner.limits.hook_timeout,
                    Phase::Route,
                    self.inner.router.dispatching(&self.context, &route, &body),
                )
                .await?;
            let started = std::time::Instant::now();
            let mut retry_at = None;
            let mut keyword_match = false;
            let mut error_digest = None;
            let error = match self.open(&route, body.clone()).await {
                Ok(mut response) => {
                    let status = response.status().as_u16();
                    self.report.upstream_status = Some(status);
                    self.report.upstream_request_id =
                        route.credential.to_str().ok().and_then(|credential| {
                            upstream_request_id(response.headers(), credential)
                        });
                    if status != 200 {
                        // A known HTTP failure must not become a successful SSE
                        // response while its error body or health state is read.
                        self.stop_keepalive().await?;
                    }
                    if status == 429 {
                        retry_at =
                            cooldown::deadline(response.headers(), std::time::SystemTime::now());
                        if retry_at.is_some() {
                            self.inner
                                .note_channel_health(
                                    &route,
                                    "http_status",
                                    Some(status),
                                    started.elapsed(),
                                    retry_at,
                                )
                                .await;
                        }
                    }
                    if status == 200 {
                        if route
                            .model_attempt
                            .as_ref()
                            .and_then(|a| a.reliability())
                            .is_some_and(|p| p.auto_disable && p.too_slow(started.elapsed()))
                        {
                            self.inner
                                .note_channel_health(
                                    &route,
                                    "slow_response",
                                    Some(status),
                                    started.elapsed(),
                                    None,
                                )
                                .await;
                        }
                        break response;
                    }
                    // A reviewed status plus a complete pure error envelope is
                    // positive rejection evidence. Status alone proves nothing.
                    // Keep overload advice separate from a 429 channel hold. The
                    // provider's reset time for a rate limit is not a 503 deadline.
                    let unavailable_until =
                        if status == 503 && response.headers().contains_key(header::RETRY_AFTER) {
                            cooldown::deadline(response.headers(), std::time::SystemTime::now())
                        } else {
                            None
                        };
                    match self.observe_rejection(&route, &mut response).await {
                        Ok(observed) => {
                            keyword_match = observed.keyword_match;
                            // This digest is only for the wallet audit. The delivery
                            // state and replay permission still require a reviewed rule.
                            if matches!(status, 429 | 503)
                                && self.report.attempts == 1
                                && self.report.delivery
                                    == crate::routing::DeliveryState::PossiblyAccepted
                                // A local SSE ping increments emitted_bytes but never
                                // advances the provider output checkpoint sequence.
                                && self.checkpoint_sequence == 0
                                && !self.report.provider_complete
                                && self.encoder.usage() == Usage::default()
                            {
                                error_digest = observed.pure_error_sha256;
                            }
                            match status {
                                429 => RelayError::UpstreamRateLimited(retry_at),
                                503 if observed.pure_error_sha256.is_some() => {
                                    RelayError::UpstreamUnavailable(unavailable_until)
                                }
                                _ => RelayError::UpstreamStatus(status),
                            }
                        }
                        Err(error) => error,
                    }
                }
                Err(error) => error,
            };
            if let Some(policy) = route
                .model_attempt
                .as_ref()
                .and_then(|a| a.reliability())
                .filter(|p| p.auto_disable && retry_at.is_none())
            {
                let status = self.report.upstream_status;
                let reason =
                    if status.is_some_and(|code| policy.disable_status_codes.includes(code)) {
                        Some("http_status")
                    } else if keyword_match {
                        Some("error_keyword")
                    } else if status.is_some() && policy.too_slow(started.elapsed()) {
                        Some("slow_response")
                    } else {
                        None
                    };
                if let Some(reason) = reason {
                    self.inner
                        .note_channel_health(&route, reason, status, started.elapsed(), None)
                        .await;
                }
            }
            // Freeze the downstream boundary before the asynchronous retry decision.
            // A pending SSE timer must not commit headers while the next charge attempt is selected.
            self.stop_keepalive().await?;
            let retry_delivery = if self.report.emitted_bytes > 0
                || self
                    .head
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .is_none()
            {
                // A local ping commits the client stream but does not erase upstream
                // evidence that permits releasing the unused reservation.
                crate::routing::DeliveryState::ResponseStarted
            } else {
                self.report.delivery
            };
            let failure = AttemptFailure {
                failure: crate::routing::Failure {
                    kind: match &error {
                        RelayError::UpstreamConnection | RelayError::RouteUnavailable => {
                            crate::routing::FailureKind::Connect
                        }
                        RelayError::Timeout(_) => crate::routing::FailureKind::Timeout,
                        RelayError::UpstreamStatus(429) | RelayError::UpstreamRateLimited(_) => {
                            crate::routing::FailureKind::RateLimited
                        }
                        RelayError::UpstreamStatus(500..=599)
                        | RelayError::UpstreamUnavailable(_) => {
                            crate::routing::FailureKind::ServerError
                        }
                        RelayError::UpstreamStatus(401 | 403) => {
                            crate::routing::FailureKind::Authentication
                        }
                        RelayError::UpstreamStatus(_) => crate::routing::FailureKind::ClientError,
                        RelayError::Cancelled => crate::routing::FailureKind::Cancelled,
                        _ => crate::routing::FailureKind::InvalidResponse,
                    },
                    delivery: retry_delivery,
                },
                http_status: self.report.upstream_status,
                response_sha256: self.report.rejection_receipt_sha256.or(error_digest),
            };
            let record = self
                .inner
                .router
                .failed(&self.context, &self.request, &route, failure);
            let next = if error_digest.is_some() {
                // A complete, non-replayable HTTP failure can close a wallet hold.
                // Give its transaction the same cancellation boundary as finalize.
                timeout(self.inner.limits.hook_timeout, record)
                    .await
                    .map_err(|_| RelayError::Timeout(Phase::Route))??
            } else {
                self.gate
                    .run(self.inner.limits.hook_timeout, Phase::Route, record)
                    .await?
            };
            let Some(next) = next else {
                let raw_status = match &error {
                    RelayError::UpstreamStatus(status) => Some(*status),
                    RelayError::UpstreamRateLimited(_) => Some(429),
                    RelayError::UpstreamUnavailable(_) => Some(503),
                    _ => None,
                };
                if let Some(mapped) = raw_status.and_then(|status| {
                    route
                        .overrides
                        .as_ref()
                        .and_then(|overrides| overrides.status_codes.get(&status))
                }) && !matches!(
                    (*mapped, &error),
                    (429, RelayError::UpstreamRateLimited(_))
                        | (503, RelayError::UpstreamUnavailable(_))
                ) {
                    return Err(RelayError::MappedUpstreamStatus(*mapped));
                }
                return Err(error);
            };
            if !matches!(next.count_plan, input_count::CountPlan::ContextMax) {
                return Err(RelayError::Unsupported(
                    "retry requires a frozen context-max candidate",
                ));
            }
            route = next;
            body = Bytes::from(self.request.upstream_body(&route)?);
            if body.len() > self.inner.limits.request_bytes {
                return Err(RelayError::Limit("encoded request"));
            }
            self.gate
                .run(self.inner.limits.header_timeout, Phase::Connect, async {
                    tokio::time::sleep(self.inner.limits.retry_backoff).await;
                    Ok(())
                })
                .await?;
        };
        let max_body = upstream_body_limit(
            response.headers(),
            response.content_length(),
            self.request.stream,
            &self.inner.limits,
        )?;
        let mut decoder = Decoder::new_with_cache_creation_mode(
            route.protocol,
            &self.inner.limits,
            route.cache_creation_mode,
        )
        .with_expected_speed(route.model_attempt.as_ref().map(|attempt| attempt.speed()))
        .with_openrouter_stream(route.payload_policy.openrouter_chat())
        .with_legacy_openrouter_usage(matches!(
            route.payload_policy,
            crate::routing::PayloadPolicy::LegacyOpenRouterChatUsageV1
        ));
        decoder.check_service_tier_headers(response.headers())?;
        if self.request.stream {
            self.stop_keepalive().await?;
            self.send_head()?;
            let limits = &self.inner.limits;
            let event_bytes = if route.protocol == UpstreamProtocol::Responses
                && body.len() > limits.event_bytes
            {
                // Responses lifecycle events can echo the request's instructions
                // and tool definitions. Allow room for that echo and the envelope.
                limits
                    .event_bytes
                    .saturating_add(body.len())
                    .min(limits.output_bytes)
            } else {
                limits.event_bytes
            };
            let mut parser = sse::Parser::new(event_bytes);
            let mut frame_ordinal = 0u64;
            let mut progress = StreamProgress::new(self.inner.limits.read_timeout);
            'read: loop {
                let read_timeout = self.inner.limits.read_timeout.min(progress.remaining()?);
                let next = if self.sse_interval().is_some() {
                    self.next_anthropic_chunk(&mut response, read_timeout)
                        .await?
                } else {
                    self.gate
                        .run(read_timeout, Phase::Read, sse::read_chunk(&mut response))
                        .await?
                };
                let Some(chunk) = next else {
                    parser.finish()?;
                    self.events(decoder.eof()?).await?;
                    break;
                };
                self.count_input(&chunk)?;
                for byte in chunk {
                    if let Some(frame) = parser.feed(byte)? {
                        frame_ordinal += 1;
                        let event = diagnostics::safe_event(frame.event.as_deref());
                        let events = decoder.frame(frame).inspect_err(|error| {
                            let channel_id = route.model_attempt.as_ref().map(|a| a.upstream_id());
                            let converter = decoder.last_converter_error;
                            let feature = decoder.last_converter_feature;
                            let responses_shape = decoder.last_responses_shape;
                            let core_reason = if converter.is_none() {
                                diagnostics::CoreProtocolReason::from_error(error)
                            } else {
                                None
                            };
                            eprintln!(
                                "core_sse_decode_failure request_id={} channel_id={channel_id:?} inbound={:?} outbound={:?} frame={} event={event} zconv={converter:?} feature={feature:?} responses_shape={responses_shape:?} core_reason={core_reason:?} code={}",
                                self.report.request_id, self.request.client, route.protocol,
                                frame_ordinal, error.code()
                            );
                            self.report.stream_frame = Some(diagnostics::StreamFrame {
                                channel_id,
                                upstream_protocol: route.protocol,
                                ordinal: frame_ordinal,
                                event: event.to_owned(),
                                converter,
                            });
                        })?;
                        progress.remaining()?;
                        if events.iter().any(stream_event_progress) {
                            progress.observe();
                        }
                        self.events(events).await?;
                        if decoder.is_done() {
                            break 'read;
                        }
                    }
                }
            }
        } else {
            let receipt_gate = self.receipt_gate();
            let mut data = Vec::new();
            loop {
                let next = receipt_gate
                    .run(self.inner.limits.read_timeout, Phase::Read, async {
                        response
                            .chunk()
                            .await
                            .map_err(|_| RelayError::UpstreamConnection)
                    })
                    .await?;
                let Some(chunk) = next else {
                    break;
                };
                self.count_input(&chunk)?;
                if data.len().saturating_add(chunk.len()) > max_body {
                    return Err(RelayError::Limit("non-stream response"));
                }
                data.extend_from_slice(&chunk);
            }
            self.events(decoder.json_bytes(&data)?).await?;
        }
        // Drop the upstream before any money write. Do not drain an unbounded
        // body after a terminal marker merely to reuse its connection.
        drop(response);
        if !self.report.provider_complete {
            return Err(RelayError::Truncated);
        }
        Ok(())
    }
    async fn run(mut self) {
        let mut error = self.execute().await.err();
        self.report.timings.elapsed_us = u64::try_from(self.started.elapsed().as_micros()).ok();
        self.report.timings.finished_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|time| time.as_secs());
        if let Err(stop_error) = self.stop_keepalive().await
            && error.is_none()
        {
            error = Some(stop_error);
        }
        self.report.usage = self.encoder.usage();
        self.report.finish_reason = self.encoder.finish_reason();
        self.report.outcome = match &error {
            None => Outcome::Completed,
            Some(RelayError::Cancelled) => Outcome::Cancelled,
            Some(RelayError::Timeout(_)) => Outcome::TimedOut,
            _ => Outcome::Failed,
        };
        let settlement = if let Some(reservation) = &self.reservation {
            match timeout(
                self.inner.limits.hook_timeout,
                self.inner.billing.finalize(reservation, &self.report),
            )
            .await
            {
                Ok(Ok(())) => Settlement::Confirmed,
                _ => Settlement::Pending,
            }
        } else if self.reserve_ambiguous {
            Settlement::Pending
        } else {
            Settlement::NotReserved
        };
        if error.is_none() && settlement != Settlement::Confirmed {
            error = Some(RelayError::SettlementPending);
        }
        if error.is_none() {
            if let Err(e) = self.send_head() {
                error = Some(e);
            }
            if error.is_none() {
                for packet in std::mem::take(&mut self.terminal) {
                    if let Err(e) = self.write(&packet).await {
                        error = Some(e);
                        break;
                    }
                }
            }
        }
        if let Some(failure) = &error
            && (failure.status() >= 500
                || (self.report.upstream_attempted && settlement == Settlement::Pending))
        {
            let limit = match failure {
                RelayError::Limit(kind) => Some(*kind),
                _ => None,
            };
            let timeout_phase = match failure {
                RelayError::Timeout(phase) => Some(*phase),
                _ => None,
            };
            // Protocol errors carry static implementation reasons, never upstream
            // payloads. Preserve failures outside decoder.frame (SSE framing,
            // output encoding and receipt merging) in the final diagnostic too.
            let protocol_reason = match failure {
                RelayError::Protocol(reason) => Some(*reason),
                _ => None,
            };
            let unsupported_reason = match failure {
                RelayError::Unsupported(reason) => Some(*reason),
                _ => None,
            };
            eprintln!(
                "core_model_failure code={} protocol_reason={protocol_reason:?} unsupported_reason={unsupported_reason:?} limit={limit:?} timeout_phase={timeout_phase:?} upstream_status={} upstream_attempted={} provider_complete={} settlement={settlement:?} request_id={} upstream_bytes={} emitted_bytes={}",
                failure.code(),
                self.report.upstream_status.unwrap_or(0),
                self.report.upstream_attempted,
                self.report.provider_complete,
                self.report.request_id,
                self.report.upstream_bytes,
                self.report.emitted_bytes,
            );
        }
        if let Some(e) = &error {
            let pending = self
                .head
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(head) = pending {
                let _ = head.send(Err(e.clone()));
            } else if !self.sender.is_closed() {
                let packet = if self.request.stream {
                    self.encoder.error_packet(e).map(Bytes::from)
                } else {
                    Err(e.clone())
                };
                // Error delivery cannot keep a cancelled or stalled request alive.
                let _ = timeout(Duration::from_millis(100), async {
                    match packet {
                        Ok(bytes) => {
                            for chunk in bytes.chunks(self.inner.limits.chunk_bytes) {
                                self.sender
                                    .send(Ok(Bytes::copy_from_slice(chunk)))
                                    .await
                                    .map_err(|_| ())?;
                            }
                        }
                        Err(error) => self.sender.send(Err(error)).await.map_err(|_| ())?,
                    }
                    Ok::<(), ()>(())
                })
                .await;
            }
        }
        let _ = self.done.send(Completion {
            report: self.report,
            settlement,
            error,
        });
    }
}

#[cfg(test)]
mod independent_966_schema_tests;

#[cfg(test)]
mod request_diagnostics_tests {
    use super::*;
    use reqwest::header::{HeaderMap, HeaderValue};

    #[test]
    fn request_ids_use_only_bounded_unambiguous_response_headers() {
        let credential = "Bearer synthetic-credential";
        let mut headers = HeaderMap::new();
        headers.insert("authorization", HeaderValue::from_static("Bearer secret"));
        headers.insert("cookie", HeaderValue::from_static("session=secret"));
        assert_eq!(upstream_request_id(&headers, credential), None);
        headers.insert("x-request-id", HeaderValue::from_static("req_test-123.4:5"));
        assert_eq!(
            upstream_request_id(&headers, credential).as_deref(),
            Some("req_test-123.4:5")
        );
        headers.append("x-request-id", HeaderValue::from_static("ambiguous"));
        assert_eq!(upstream_request_id(&headers, credential), None);
        for value in [
            "".to_owned(),
            "x".repeat(129),
            "Bearer secret".to_owned(),
            "https://example.test/request".to_owned(),
            "synthetic-credential".to_owned(),
            "req_synthetic-credential_echo".to_owned(),
        ] {
            headers.insert("x-request-id", HeaderValue::from_str(&value).unwrap());
            assert_eq!(upstream_request_id(&headers, credential), None);
        }
        headers.remove("x-request-id");
        headers.insert("request-id", HeaderValue::from_static("req_anthropic"));
        assert_eq!(
            upstream_request_id(&headers, credential).as_deref(),
            Some("req_anthropic")
        );
        headers.remove("request-id");
        headers.insert(
            "x-oneapi-request-id",
            HeaderValue::from_static("2026112812345678request"),
        );
        assert_eq!(
            upstream_request_id(&headers, credential).as_deref(),
            Some("2026112812345678request")
        );
    }
}

#[cfg(test)]
mod anthropic_stream_tests;
