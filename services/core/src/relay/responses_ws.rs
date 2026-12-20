//! Responses WebSocket protocol state, independent of transport and money.
//!
//! Nothing here opens a socket or authorizes a model call. The host must bind
//! `PreparedCreate::wire_bytes` to its reservation before writing those bytes.
use serde::{
    Deserialize,
    de::{MapAccess, Visitor},
};
use serde_json::{Value, value::RawValue};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

use super::{ClientProtocol, Limits, RelayError, Request, Route, UpstreamProtocol};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ProtocolError(pub &'static str);

type Result<T> = std::result::Result<T, ProtocolError>;

/// An entire session retires at these bounds; IDs are never evicted and then
/// accidentally admitted again. Neither bound creates an unbounded queue.
pub(crate) const MAX_SESSION_TURNS: usize = 256;
const MAX_SESSION_CONTROLS: usize = 256;
const MAX_ID_BYTES: usize = 256;

struct Object(BTreeMap<String, Box<RawValue>>);
impl<'de> Deserialize<'de> for Object {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct ObjectVisitor;
        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = Object;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an unambiguous WebSocket event object")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Object, A::Error> {
                let mut keys = BTreeSet::new();
                let mut fields = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !keys.insert(key.to_ascii_lowercase()) {
                        return Err(serde::de::Error::custom("duplicate event key"));
                    }
                    fields.insert(key, map.next_value()?);
                }
                Ok(Object(fields))
            }
        }
        d.deserialize_map(ObjectVisitor)
    }
}

fn object(bytes: &[u8], limit: usize) -> Result<Object> {
    if bytes.len() > limit {
        return Err(ProtocolError("WebSocket event exceeds byte limit"));
    }
    // RawValue retains tool-schema order. This first bounded parse also enforces
    // serde_json's normal nesting limit before any raw-value sub-object parse.
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|_| ProtocolError("invalid WebSocket JSON or nesting"))?;
    if !value.is_object() {
        return Err(ProtocolError("WebSocket event must be an object"));
    }
    serde_json::from_slice(bytes).map_err(|_| ProtocolError("ambiguous WebSocket object"))
}

/// Classify client frames without materializing the request body. The create
/// and control parsers still validate the entire envelope before admission.
pub(crate) fn event_type(bytes: &[u8]) -> Option<Cow<'_, str>> {
    #[derive(Deserialize)]
    struct Header<'a> {
        #[serde(rename = "type", borrow)]
        kind: Cow<'a, str>,
    }
    serde_json::from_slice::<Header<'_>>(bytes)
        .ok()
        .map(|header| header.kind)
}

fn identity(raw: Option<&RawValue>) -> Result<Option<String>> {
    let Some(raw) = raw else { return Ok(None) };
    let value: Value =
        serde_json::from_str(raw.get()).map_err(|_| ProtocolError("invalid identity"))?;
    if value.is_null() {
        return Ok(None);
    }
    let value = value
        .as_str()
        .ok_or(ProtocolError("identity must be a string"))?;
    // Fixed Go metadata treats null/empty optional event and stream IDs as absent.
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() > MAX_ID_BYTES || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(ProtocolError("invalid identity"));
    }
    Ok(Some(value.to_owned()))
}

fn take_bool(fields: &mut BTreeMap<String, Box<RawValue>>, name: &str) -> Result<Option<bool>> {
    fields
        .remove(name)
        .map(|v| {
            serde_json::from_str(v.get()).map_err(|_| ProtocolError("generate must be a boolean"))
        })
        .transpose()
}

#[derive(Debug)]
pub(crate) struct Create {
    pub event_id: Option<String>,
    pub stream_id: Option<String>,
    pub previous_response_id: Option<String>,
    pub generate: Option<bool>,
    pub(crate) model: Option<String>,
    /// Existing Request parsing/policy checks run on this JSON. Stateful fields
    /// are restored only by prepare(), for the admitted Responses WS route.
    pub request_json: Vec<u8>,
}

impl Create {
    pub(crate) fn parse(bytes: &[u8], limit: usize) -> Result<Self> {
        // Match HTTP Responses request admission, including SDK placeholders
        // and equal repeated model fields. Enforce the original frame budget
        // before normalization so dropping fields cannot bypass the limit.
        if bytes.len() > limit {
            return Err(ProtocolError("WebSocket event exceeds byte limit"));
        }
        let normalized = super::request_wire::normalize(ClientProtocol::Responses, bytes)
            .map_err(|_| ProtocolError("ambiguous WebSocket object"))?;
        let Object(mut outer) = object(&normalized, limit)?;
        let kind = outer
            .remove("type")
            .ok_or(ProtocolError("missing event type"))?;
        if kind.get() != "\"response.create\"" {
            // Compare decoded text too, so valid escaped JSON has the same meaning.
            if serde_json::from_str::<String>(kind.get()).ok().as_deref() != Some("response.create")
            {
                return Err(ProtocolError("expected response.create"));
            }
        }
        let event_id = identity(outer.remove("event_id").as_deref())?;
        let stream_id = identity(outer.remove("stream_id").as_deref())?;
        let outer_generate = take_bool(&mut outer, "generate")?;
        if outer.contains_key("response") && outer.contains_key("request") {
            return Err(ProtocolError("mixed create envelopes"));
        }
        let wrapped = outer.remove("response").or_else(|| outer.remove("request"));
        let mut fields = if let Some(request) = wrapped {
            if !outer.is_empty() {
                return Err(ProtocolError("mixed wrapped and flat create fields"));
            }
            let normalized = super::request_wire::normalize(
                ClientProtocol::Responses,
                request.get().as_bytes(),
            )
            .map_err(|_| ProtocolError("ambiguous WebSocket request"))?;
            object(&normalized, limit)?.0
        } else {
            outer
        };
        let inner_generate = take_bool(&mut fields, "generate")?;
        if matches!((outer_generate, inner_generate), (Some(a), Some(b)) if a != b) {
            return Err(ProtocolError("conflicting generate fields"));
        }
        let generate = outer_generate.or(inner_generate);
        let previous_response_id = match fields.remove("previous_response_id") {
            Some(value) if value.get() == "null" => None,
            value => identity(value.as_deref())?,
        };
        // These are HTTP transport controls, not provider generation fields.
        // Background work cannot be accounted by this synchronous turn owner.
        if fields
            .get("background")
            .is_some_and(|v| v.get() != "false" && v.get() != "null")
        {
            return Err(ProtocolError("background Responses are not supported"));
        }
        for name in ["background", "stream", "stream_options"] {
            fields.remove(name);
        }
        let model = fields
            .get("model")
            .and_then(|value| serde_json::from_str(value.get()).ok());
        let request_json =
            serde_json::to_vec(&fields).map_err(|_| ProtocolError("invalid create"))?;
        Ok(Self {
            event_id,
            stream_id,
            previous_response_id,
            generate,
            model,
            request_json,
        })
    }

    /// Serialize with the selected route's policy and commit the actual frame.
    pub(crate) fn prepare_selected(
        &self,
        request: &Request,
        route: &Route,
        limits: &Limits,
    ) -> std::result::Result<PreparedCreate, RelayError> {
        if request.client != ClientProtocol::Responses
            || route.protocol != UpstreamProtocol::Responses
            || !route.is_available()
        {
            return Err(RelayError::RouteUnavailable);
        }
        let selected_body = request.upstream_body(route)?;
        self.prepare(&selected_body, limits.request_bytes)
            .map_err(|error| RelayError::Invalid(error.0))
    }

    fn prepare(&self, selected_body: &[u8], limit: usize) -> Result<PreparedCreate> {
        let Object(mut fields) = object(selected_body, limit)?;
        for forbidden in [
            "type",
            "event_id",
            "stream_id",
            "previous_response_id",
            "generate",
        ] {
            if fields.contains_key(forbidden) {
                return Err(ProtocolError("selected body contains WS envelope fields"));
            }
        }
        for name in ["stream", "stream_options", "background"] {
            fields.remove(name);
        }
        let mut put = |key: &str, value: Value| -> Result<()> {
            fields.insert(
                key.to_owned(),
                RawValue::from_string(value.to_string())
                    .map_err(|_| ProtocolError("invalid create envelope"))?,
            );
            Ok(())
        };
        put("type", Value::String("response.create".into()))?;
        // Client event_id is local duplicate/control identity, matching the old
        // adapter which strips it from create. stream_id remains a wire field.
        if let Some(id) = &self.stream_id {
            put("stream_id", Value::String(id.clone()))?;
        }
        if let Some(id) = &self.previous_response_id {
            put("previous_response_id", Value::String(id.clone()))?;
        }
        if let Some(generate) = self.generate {
            put("generate", Value::Bool(generate))?;
        }
        let wire_bytes =
            serde_json::to_vec(&fields).map_err(|_| ProtocolError("invalid create"))?;
        if wire_bytes.len() > limit {
            return Err(ProtocolError("prepared create exceeds byte limit"));
        }
        let wire_sha256 = Sha256::digest(&wire_bytes).into();
        let mut hash = Sha256::new();
        hash.update(b"lmm-responses-ws-create-frame-v1\0");
        hash.update((wire_bytes.len() as u64).to_be_bytes());
        hash.update(&wire_bytes);
        Ok(PreparedCreate {
            wire_bytes,
            wire_sha256,
            frame_commitment: hash.finalize().into(),
        })
    }
}

#[derive(Debug)]
pub(crate) struct PreparedCreate {
    pub wire_bytes: Vec<u8>,
    /// Existing reservation-contract raw-wire digest; never a POST-body digest.
    pub wire_sha256: [u8; 32],
    /// Independent transport-domain commitment for the WS request fingerprint.
    pub frame_commitment: [u8; 32],
}

pub(crate) fn turn_id(
    actor: &[u8; 32],
    session: &[u8; 32],
    sequence: u64,
    event_id: Option<&str>,
) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"lmm-responses-ws-turn-v1\0");
    hash.update(actor);
    hash.update(session);
    match event_id {
        Some(id) => {
            hash.update([1]);
            hash.update((id.len() as u64).to_be_bytes());
            hash.update(id.as_bytes());
        }
        None => {
            hash.update([0]);
            hash.update(sequence.to_be_bytes());
        }
    }
    hash.finalize().into()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Attribution {
    Active,
    Foreign,
    Control,
    Idle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TerminalOutcome {
    Completed,
    Incomplete,
    Failed,
    Cancelled,
}

/// An observed terminal boundary is not settlement or proof of zero usage.
/// The host decodes these exact counters with the existing provider decoder,
/// persists its private observation, and keeps absent/invalid counters held.
pub(crate) struct TerminalReceipt<'a> {
    pub outcome: TerminalOutcome,
    pub usage: Option<&'a Value>,
}

pub(crate) fn terminal(value: &Value) -> Result<Option<TerminalReceipt<'_>>> {
    let kind = value["type"]
        .as_str()
        .ok_or(ProtocolError("missing upstream event type"))?;
    let outcome = match kind {
        "response.completed" | "response.done" => match value["response"]["status"].as_str() {
            Some("completed") => TerminalOutcome::Completed,
            Some("incomplete") => TerminalOutcome::Incomplete,
            Some("failed") => TerminalOutcome::Failed,
            Some("cancelled" | "canceled") => TerminalOutcome::Cancelled,
            _ => return Err(ProtocolError("invalid terminal response status")),
        },
        "response.incomplete" => TerminalOutcome::Incomplete,
        "response.failed" | "response.error" | "error" => TerminalOutcome::Failed,
        "response.cancelled" | "response.canceled" => TerminalOutcome::Cancelled,
        _ => return Ok(None),
    };
    let usage = value["response"].get("usage").filter(|v| !v.is_null());
    if usage.is_some_and(|v| !v.is_object()) {
        return Err(ProtocolError("invalid terminal usage object"));
    }
    Ok(Some(TerminalReceipt { outcome, usage }))
}

struct Active {
    sequence: u64,
    event_id: Option<String>,
    stream_id: Option<String>,
    response_id: Option<String>,
}

/// Single owner state machine: finish() is called only after the detached
/// finalizer resolves. Merely observing a terminal does not admit another turn.
#[derive(Default)]
pub(crate) struct Correlation {
    sequence: u64,
    active: Option<Active>,
    creates: BTreeSet<String>,
    responses: BTreeSet<String>,
    controls: BTreeSet<String>,
    control_records: BTreeMap<String, ControlRecord>,
}
struct ControlRecord {
    turn: Option<u64>,
    stream_id: Option<String>,
    response_id: Option<String>,
    pending: bool,
}
impl Correlation {
    pub(crate) fn begin(&mut self, create: &Create) -> Result<u64> {
        if self.active.is_some() {
            return Err(ProtocolError("another response is active"));
        }
        if self.sequence >= MAX_SESSION_TURNS as u64 {
            return Err(ProtocolError("session turn limit"));
        }
        if let Some(id) = &create.event_id
            && (self.controls.contains(id) || !self.creates.insert(id.clone()))
        {
            return Err(ProtocolError("duplicate event identity"));
        }
        self.sequence += 1;
        self.active = Some(Active {
            sequence: self.sequence,
            event_id: create.event_id.clone(),
            stream_id: create.stream_id.clone(),
            response_id: None,
        });
        for record in self.control_records.values_mut() {
            if record.pending && record.turn.is_none() {
                record.turn = Some(self.sequence);
            }
        }
        Ok(self.sequence)
    }

    // Identity registration also serves legacy idle controls. Ownership of a
    // cancel is checked separately by authorize_cancel before registration.
    pub(crate) fn register_control(&mut self, event_id: &str) -> Result<()> {
        if event_id.is_empty()
            || event_id.len() > MAX_ID_BYTES
            || !event_id.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(ProtocolError("invalid control identity"));
        }
        if self.controls.len() >= MAX_SESSION_CONTROLS {
            return Err(ProtocolError("session control limit"));
        }
        if self.creates.contains(event_id) || !self.controls.insert(event_id.into()) {
            return Err(ProtocolError("duplicate control identity"));
        }
        Ok(())
    }

    /// A rejected admission has no reservation or provider write. Retain used
    /// event IDs, but let the same socket accept the next independent create.
    pub(crate) fn reject_unreserved(&mut self, sequence: u64) {
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.sequence == sequence)
        {
            self.active = None;
            // These controls predate a rejected admission. Preserve the pending
            // records and rebind them when a real provider turn is admitted.
            for record in self.control_records.values_mut() {
                if record.pending && record.turn == Some(sequence) {
                    record.turn = None;
                }
            }
        }
    }

    /// Keep legacy non-create controls on the existing socket. Registration
    /// precedes the write so an immediate error cannot race its identity.
    pub(crate) fn authorize_control(&mut self, bytes: &[u8], limit: usize) -> Result<()> {
        let Object(mut fields) = object(bytes, limit)?;
        let kind = identity(fields.remove("type").as_deref())?
            .ok_or(ProtocolError("missing control type"))?;
        if kind == "response.create" {
            return Err(ProtocolError("expected control"));
        }
        if kind == "response.cancel" {
            return self.authorize_cancel(bytes, limit);
        }
        let event_id = identity(fields.remove("event_id").as_deref())?;
        let stream_id = identity(fields.remove("stream_id").as_deref())?;
        let response_id = identity(fields.remove("response_id").as_deref())?;
        self.record_control(event_id, stream_id, response_id)
    }

    fn record_control(
        &mut self,
        event_id: Option<String>,
        stream_id: Option<String>,
        response_id: Option<String>,
    ) -> Result<()> {
        // Without an event ID, a later asynchronous error cannot identify this
        // control. Forward it without consuming an unreleasable registry slot.
        let Some(id) = event_id else {
            return Ok(());
        };
        let bytes = id.len()
            + stream_id.as_ref().map_or(0, String::len)
            + response_id.as_ref().map_or(0, String::len);
        let retained: usize = self
            .control_records
            .iter()
            .map(|(id, r)| {
                id.len()
                    + r.stream_id.as_ref().map_or(0, String::len)
                    + r.response_id.as_ref().map_or(0, String::len)
            })
            .sum();
        if self.control_records.values().filter(|r| r.pending).count() >= 32
            || retained + bytes > 64 * 1024
        {
            return Err(ProtocolError("pending control limit"));
        }
        self.register_control(&id)?;
        self.control_records.insert(
            id,
            ControlRecord {
                turn: self.active.as_ref().map(|active| active.sequence),
                stream_id,
                response_id,
                pending: true,
            },
        );
        Ok(())
    }

    /// Control errors stay separate from model terminal evidence, even after
    /// their originating turn has completed or another response has started.
    pub(crate) fn control_error(&mut self, event: &mut Value) -> Result<bool> {
        if event["type"] != "error" {
            return Ok(false);
        }
        let reference = event["error"]["event_id"]
            .as_str()
            .or_else(|| event["event_id"].as_str())
            .map(str::to_owned);
        let Some(reference) = reference else {
            return Ok(false);
        };
        let Some(record) = self.control_records.get_mut(&reference) else {
            return Ok(false);
        };
        if event
            .get("stream_id")
            .is_some_and(|id| !id.is_null() && id.as_str() != record.stream_id.as_deref())
        {
            return Err(ProtocolError("conflicting control identity"));
        }
        event["event_id"] = Value::String(reference);
        if let Some(id) = &record.stream_id {
            event["stream_id"] = Value::String(id.clone());
        }
        record.pending = false;
        Ok(true)
    }

    pub(crate) fn authorize_cancel(&mut self, bytes: &[u8], limit: usize) -> Result<()> {
        let Object(mut fields) = object(bytes, limit)?;
        if identity(fields.remove("type").as_deref())?.as_deref() != Some("response.cancel") {
            return Err(ProtocolError("expected response.cancel"));
        }
        let event_id = identity(fields.remove("event_id").as_deref())?;
        let stream_id = identity(fields.remove("stream_id").as_deref())?;
        let response_id = identity(fields.remove("response_id").as_deref())?;
        let active = self
            .active
            .as_ref()
            .ok_or(ProtocolError("no active response"))?;
        if !fields.is_empty()
            || stream_id.is_some() && stream_id != active.stream_id
            || response_id.is_some() && response_id != active.response_id
        {
            return Err(ProtocolError("cancel does not match active response"));
        }
        self.record_control(event_id, stream_id, response_id)
    }

    pub(crate) fn attribute(&mut self, value: &Value) -> Result<Attribution> {
        let kind = value["type"]
            .as_str()
            .ok_or(ProtocolError("missing upstream event type"))?;
        let Some(active) = self.active.as_mut() else {
            return Ok(Attribution::Idle);
        };
        let read_id = |value: &Value| -> Result<Option<String>> {
            if value.is_null() {
                return Ok(None);
            }
            let id = value
                .as_str()
                .ok_or(ProtocolError("invalid upstream identity"))?;
            if id.is_empty() || id.len() > MAX_ID_BYTES {
                return Err(ProtocolError("invalid upstream identity"));
            }
            Ok(Some(id.into()))
        };
        let stream = read_id(&value["stream_id"])?;
        if stream
            .as_ref()
            .zip(active.stream_id.as_ref())
            .is_some_and(|(a, b)| a != b)
        {
            return Ok(Attribution::Foreign);
        }
        let top_id = read_id(&value["response_id"])?;
        let nested_id = read_id(&value["response"]["id"])?;
        if top_id
            .as_ref()
            .zip(nested_id.as_ref())
            .is_some_and(|(a, b)| a != b)
        {
            return Err(ProtocolError("conflicting upstream response identity"));
        }
        let response_id = top_id.or(nested_id);
        if response_id.as_ref().is_some_and(|id| {
            self.responses.contains(id)
                || active
                    .response_id
                    .as_ref()
                    .is_some_and(|current| current != id)
        }) {
            return Ok(Attribution::Foreign);
        }
        if kind == "error" {
            let reference = read_id(&value["error"]["event_id"])?;
            if let Some(reference) = reference {
                if self.controls.contains(&reference) {
                    return Ok(Attribution::Control);
                }
                if active.event_id.as_ref() != Some(&reference) {
                    return Ok(Attribution::Foreign);
                }
            } else {
                // Without an explicit create reference a provider error could be
                // rejection of a cancel/control. Never borrow active usage.
                return Ok(Attribution::Control);
            }
        }
        if active.response_id.is_none() {
            if matches!(kind, "response.created" | "response.in_progress") {
                active.response_id =
                    Some(response_id.ok_or(ProtocolError("missing created response identity"))?);
            } else if kind != "error" {
                return Ok(Attribution::Foreign);
            }
        }
        Ok(Attribution::Active)
    }

    /// Preserve the old local stream identity when the provider omits it. This
    /// runs only after active-response attribution, never for a foreign frame.
    pub(crate) fn decorate_active(&self, event: &mut Value) {
        if event["type"]
            .as_str()
            .is_some_and(|kind| kind == "error" || kind.starts_with("response."))
            && event.get("stream_id").is_none()
            && let Some(stream_id) = self
                .active
                .as_ref()
                .and_then(|active| active.stream_id.as_ref())
        {
            event["stream_id"] = Value::String(stream_id.clone());
        }
    }

    pub(crate) fn finish(&mut self, sequence: u64) -> Result<()> {
        if self
            .active
            .as_ref()
            .is_none_or(|active| active.sequence != sequence)
        {
            return Err(ProtocolError("stale turn finalizer"));
        }
        if let Some(id) = self.active.take().and_then(|active| active.response_id) {
            self.responses.insert(id);
        }
        for record in self.control_records.values_mut() {
            if record.turn == Some(sequence) {
                record.pending = false;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "responses_ws_tests.rs"]
mod tests;
