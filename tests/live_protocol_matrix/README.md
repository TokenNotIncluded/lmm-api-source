# Protocol matrix: local mock first, optional real providers

## Run without any API key

```sh
python -B tests/live_protocol_matrix/mock_matrix.py --output mock-matrix.json
```

The mock binds only 127.0.0.1, uses a random synthetic credential and disables proxies and redirects. It reuses the mocklab protocol renderers; it validates the full three-turn history, exact tool identities and arguments, decodes generated PNG pixels, and rejects invalid required fields. Four protocol targets exercise the same matrix runner over actual HTTP, then inject expected 400/401/429/503, malformed and truncated responses, invalid finish states and missing usage. The output distinguishes matrix successes from expected fault detections, and checks one mock request per client request. This is a client-to-mock test, not a gateway or external-provider result.

The workflow automatically runs this mock on Windows/Linux/macOS without secrets. Its manual `mock_core` input executes the existing native Core HTTP four-by-four protocol matrix and real OS process tests using restricted database roles, a dedicated ephemeral PostgreSQL service and loopback synthetic providers. The Windows Core build remains a separate platform diagnostic; there is no attempt to run a Linux daemon natively on Windows.

## Optional real model testing

The delivery gate has three different evidence levels:

1. **Runner tests** (offline loopback HTTP; no upstream/billing) on Windows, Linux and macOS.
2. **Windows Core** (native Rust relay tests, no production database; does not establish production behavior).
3. **Live** (actual HTTP through the selected LMM gateway and real providers, using a separate limited test API key; no account or key creation and no payment/admin operations).

Run the workflow [Live protocol matrix and Windows Core regressions](../../.github/workflows/live-protocol-matrix.yml) manually. It defaults to mock tests (and the manual Core test gate). Changes to this runner or its workflow also execute the three-platform offline suite automatically on main pushes and pull requests; no provider calls or Windows Core builds are triggered by those events. To run live requests, configure the dedicated repository Actions secret `LMM_MATRIX_API_KEY`, select `run_live`, one client OS and an explicit target list. The hosted live job uses the active public gateway, https://api.lmm.best; native.api.lmm.best is retired. A separately authorized local test may use the script's explicit --base argument. Use a **limited balance/key quota** and a known affordable group. Never use a provider or production administrator key. The request count and output cap do not impose a monetary cap on providers: input, reasoning, minimum charges or pricing may still apply. Do not run an exhaustive catalog sweep without a reviewed spending limit.

Example target JSON (replace placeholders with exact authorized model IDs from `/v1/models`):

```json
[
  {"model":"YOUR_OPENAI_MODEL","protocol":"chat","tools":true,"fields":true,"tokens":128},
  {"model":"YOUR_OPENAI_MODEL","protocol":"responses","tools":true,"fields":true,"tokens":256},
  {"model":"YOUR_ANTHROPIC_MODEL","protocol":"anthropic","tools":true,"fields":true},
  {"model":"YOUR_GEMINI_MODEL","protocol":"gemini","tools":true,"fields":true}
]
```

Use explicit pairs to test protocol conversion as well as each provider's native path. Add further model IDs (including DeepSeek, Qwen, GLM, etc.) with the protocols supported by their channel and price plan. The runner never guesses that an arbitrary model supports every protocol.

Each pair checks catalog visibility, non-streaming text, stored client-side conversation history across three calls, SSE text, terminal framing and usage presence. The optional `tools` flag tests actual function-call arguments and a follow-up tool result, preserving Chat tool_call_id, Responses call_id (not item id), Anthropic tool_use_id and Gemini provider parts / thoughtSignature. The optional `fields` flag probes Chat metadata and legacy max_tokens; Responses originator, client_metadata and metadata; Anthropic user metadata and fractional sampling; Gemini generationConfig. Malformed optional counters, contradictory totals/cache partitions, missing usage or required token counters, incomplete stream, wrong marker, malformed JSON, HTTP failures and blocked dependencies/budget are non-passing results. Output usage beyond the explicit request bound is a failure. For a reviewed cache-write tariff that requires a provider aggregate, explicitly set `"cache_write":true` for a Chat, Responses or Anthropic target; absent evidence is a failure, not an implicit zero. The field suite also probes equal output-limit aliases. Opt in to `"negative":true` to send missing input, wrong input type, missing model (where applicable) and conflicting output limits. These cases require HTTP 400/422 with structured diagnostic evidence; acceptance, authentication failure, throttling or upstream failure is not a pass. The report records the expected field and whether a provider field path actually identifies it. Opt in to `"vision":true` only for a documented image-capable model: the runner generates a small random solid-color PNG in memory, sends it using the protocol-specific image shape and checks the returned color. No external image URL is fetched. A completed response, protocol-specific successful finish reason, valid usage and bounded output are all required. Set `tokens` higher (up to 512) for known reasoning models if the selected cap prevents text output. No automatic retry or service tier upgrade.

For example, PowerShell, **after** setting the test key securely in the process environment:

```powershell
$env:LMM_MATRIX_TARGETS='[{"model":"YOUR_MODEL","protocol":"responses","fields":true,"tools":true}]'
python -B tests/live_protocol_matrix/live_matrix.py --max-requests 12 --output live-matrix.json
```

Linux/macOS use the same Python invocation with the two environment variables set securely. Run offline regression separately:

```sh
python -B -m unittest discover -s tests/live_protocol_matrix -v
```

Report rows retain model, ingress protocol, case, HTTP status, allowlisted error type/code/parameter and top-level field hints (unknown provider values are redacted), request ID when available, elapsed time, SSE frame count, usage presence and blocked dependencies. They omit generated text, raw upstream errors, credentials and prompt history. One failure cannot become a passing case because the HTTP status is 200. A live result qualifies only the deployed endpoint at the time of that request, not the runner commit or its upstream routing/financial records. Match sanitized request IDs against authorized Core traces and settlement receipts separately. This suite does not test payment, SDK binaries, audio, other image formats, context compaction, cancellation, reconnect, rate-limit/failover injection, WebSocket or ledger settlement; use the existing isolated Core regressions for those paths, and distinguish unverified real-provider behavior.

A passing loopback fixture is not a live provider result. If the key is missing, live invocation fails before the first request.
