# Rust model relay

This Rust library owns protocol conversion, bounded provider transport and
output checkpoints. `model_http::ModelGateway` supplies public authentication,
frozen routing, durable reservations and ledger settlement. The configured
host controls whether model traffic is enabled.

## Supported surface

Clients and upstreams include OpenAI Chat Completions, Responses, Anthropic
Messages and Gemini GenerateContent. They support JSON and SSE, one candidate,
text, function tools and tool results. Native Gemini input also binds its model
and streaming operation from the HTTP path.

User messages accept Chat `image_url`, Responses `input_image`, Anthropic
`image` with URL/base64 sources, and Gemini `inlineData` images. Inline PNG,
JPEG, GIF and WebP images convert between all four protocols within the existing
request-body limit. Chat and Responses retain image `detail` values and the
order of text/image blocks. Explicit `low`, `high` or `original` detail requires
an OpenAI protocol route; a different target rejects that request.

Core forwards HTTP(S) image references without fetching them. Chat, Responses
and Anthropic accept these references; Gemini conversion requires inline image
data because a plain URL supplies no trusted media type. Provider `file_id` and
Gemini `fileData` references remain unsupported until file ownership is bound.
External model reservations use the frozen supplier context bound, and final
image input charges use supplier token counts rather than encoded image length.
The exact Responses text counter rejects image input.

The route selects the complete upstream operation URL and real model name.
Gemini streaming needs `:streamGenerateContent?alt=sse`; JSON needs
`:generateContent`. The client still sees its requested model alias.

The bounded internal block format keeps function call IDs separate from
Responses output-item IDs. It keeps tool argument fragments, thinking text,
provider signatures, usage and finish reasons separate. Responses event
sequence numbers are increasing. Length-limited tool JSON remains incomplete;
a normal tool completion with invalid JSON is an error. An HTTP EOF without a
required semantic end is an error, never an invented success.

Anthropic cache-read and cache-creation tokens are added to its uncached input
count. Gemini thoughts are included in normalized output usage. Missing usage
stays `None`, not zero. Counters cannot decrease or overflow; invalid counters leave the last accepted snapshot unchanged. Thinking text
uses `reasoning_content` for Chat and reasoning-summary items for Responses.
Plain-text signatures use the Chat `content_details` extension or Responses item metadata. These details are preserved on output; replay of signed plain-text history is not yet supported.
Opaque signatures remain provider-tagged metadata, not fabricated OpenAI
reasoning tokens. They cannot be replayed to a different provider.

This is deliberately not a universal lossless bridge. Audio, video,
multiple candidates, hosted/server tools, encrypted or stateful Responses
history, annotated Responses output, unsupported provider content blocks and
unsupported finish reasons fail explicitly. Unrecognized extension fields in protocol request envelopes are removed before routing and dispatch; documented but unimplemented controls still fail explicitly. Arbitrary user schemas, tool arguments, tool response JSON, and opaque state are not filtered. Optional null image details and file IDs are treated as omitted; actual file references still require ownership binding. Gemini REST snake_case aliases are canonicalized at known envelope positions; equal aliases collapse, conflicting aliases fail. A body model spelled as the matching models/ resource name is accepted, but the URL model remains authoritative. Anthropic redacted-thinking blocks
are not supported. Chat streams that fragment the tool name/ID before the
initial complete identity are not supported. Multiple signed thinking blocks
are returned as provider-tagged details; replay of those details is not yet a
supported input. Provider-specific features must not be silently discarded.

## Integration contract

`RouteProvider::select` receives the verified actor/key context and normalized
request. Return an immutable Rust-owned `Route`, including its price version,
complete URL, credential and model. Do not query or wait for Go in this method.
Route origins must come from trusted active configuration, not request input.
HTTPS is mandatory except for explicit numeric loopback upstreams. Redirects,
URL credentials, credential query parameters and ambient proxy settings are
not used. Upstream error bodies and credentials are not returned to clients.

`Billing::reserve` must authorize the actor/key, payer, team restrictions,
budget and subscription policy, then commit a durable reservation. It must be
idempotent by `RequestContext.request_id`. Return only a reservation handle,
not a SQL connection or transaction. The relay sends no model request until
this hook succeeds. The relay does not import SQLx or a Go extension client.

`Billing::finalize` runs exactly once in each live worker after a reservation
handle was returned, including cancellation, timeout and upstream failure.
The adapter must make the durable operation idempotent across retries/restarts.
It must persist a final charge or a durable reconciliation obligation. Missing
usage, an ambiguous send, failed finalization and a reservation timeout are
not evidence of zero cost. A cancelled reserve future may already have
committed: recover by request ID. The billing implementation must own a
persistent sweeper/recovery queue; an in-process callback is not sufficient.

The client may receive streaming deltas before settlement. Successful terminal
markers (`[DONE]`, `response.completed`, `response.incomplete`) and a JSON 200
response are withheld until finalization confirms persistence. Finalization
failure is a `settlement_pending` error. A report's outcome describes upstream
work; a later client delivery failure is reported separately in Completion.

Integration sketch (not a public route):

```rust,ignore
let request = Request::parse(ClientProtocol::Chat, body, &limits)?;
let session = relay.start(request, verified_context)?;
let (response, completion) = session.into_http().await?;
// Observe Completion and durable reconciliation state outside the HTTP body.
// Route registration and authentication belong to the final integration task.
```

## Resource and shutdown limits

Defaults: 16 admitted requests; 8 queued chunks per request; 16 KiB per normal
output chunk; 2 MiB input body; 256 KiB SSE event; 1 MiB accumulated output;
256 KiB per tool's arguments; 128 output blocks; 64 MiB total upstream bytes.
There is no unbounded event queue. HTTP chunks are consumed byte by byte by the
SSE framer, so a large network chunk does not create an unbounded event list.
Both source and JSON-escaped output have explicit limits. JSON escaping and
Responses final snapshots require extra bounded copies; these figures are
not an RSS guarantee. Allocator, TLS, HTTP, JSON tree and kernel socket buffers
are additional. Increase concurrency/output caps only after a memory load test.

Defaults: 5 s connect; 30 s headers; 30 s idle read; 10 s slow-client write;
300 s forwarding deadline; 10 s per billing/routing hook. Bounded money cleanup can continue after the forwarding deadline. Client-body drop cancels reading,
writing and the upstream request. The reservation and finalizer have their own
short deadline and are not aborted just because the client disconnected.

Retry defaults to zero. The public model gateway uses the configured routing
plan and at most eight frozen candidate bindings. `RouteProvider::dispatching`
persists the selected binding before a send; `RouteProvider::failed` receives
typed delivery evidence and may return the next original candidate. It never
creates another reservation or invokes an intermediate finalizer. The optional
relay-only `connect_retries` setting is still forbidden by the public gateway.

HTTP statuses alone, redirects, read failures, partial output, header timeouts
and ambiguous POST failures are not replayed. A reviewed provider context can
declare pre-acceptance rejection statuses, but retry additionally requires a
complete pure error envelope without generation, usage or tool evidence and an
allowed route failure cause. `Report.delivery` and the rejection receipt digest
carry that classification to billing. The first sales quote remains frozen
through authorized cross-group fallback. See the routing guide's
[retry and session affinity contract](../routing/README.md#model-http-retry-and-session-affinity).
Reqwest's own retry policy is disabled; retries do not reset the total deadline.

`Relay::drain(grace)` closes admission atomically, waits for current requests,
then cancels remaining upstreams and waits for bounded hooks. It reports both
cancelled and remaining workers. The host must inspect `remaining`; do not
claim success while work remains. Drop upstream bodies after terminal events
instead of consuming arbitrary trailing bytes to reuse a connection. Idle
connection pooling is disabled to avoid retaining connections for an unbounded
set of configured origins; active connections and HTTP/2 windows are bounded.

Stopping Go does not notify or cancel relay workers. The acceptance test builds
and starts the actual Go extension binary, reads a Rust HTTP stream, kills Go,
then checks later output and one finalization. This is not a Rust/container
restart test. A single Rust instance restart can break a stream. Zero lost
tokens across restarts requires deployment-level draining and multiple healthy
instances, and is not guaranteed here.

## Reproduce verification

Use the repository's pinned Rust and Go tools through `mise exec`. PostgreSQL is
needed only for existing core database tests, not the relay HTTP tests. No provider
account, production database, API key or paid model call is used by these tests.

```sh
export GOWORK=off
(cd services/extensions && mise exec -- go build -mod=readonly -o /tmp/lmm-relay-extension ./cmd/extensions)
export LMM_RELAY_EXTENSION_BIN=/tmp/lmm-relay-extension
mise exec -- cargo fmt --manifest-path services/core/Cargo.toml --all --check
mise exec -- cargo clippy --manifest-path services/core/Cargo.toml --locked --all-targets -- -D warnings
mise exec -- cargo test --manifest-path services/core/Cargo.toml --locked --test relay_http -- --nocapture
# Set DATABASE_URL to an isolated test PostgreSQL instance before all-targets.
mise exec -- cargo test --manifest-path services/core/Cargo.toml --locked --all-targets -- --nocapture
python3 -B scripts/test-core-boundaries.py
```

The real Go process test fails, rather than silently skipping, when its binary
is not supplied. The CI evidence artifact includes the tested commit, strict
checks, test output, boundary checks and task-source snapshot. The PR records
which exact run has passed. Source submission alone is not a passing result.
