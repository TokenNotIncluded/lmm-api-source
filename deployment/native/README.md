# Native staging and reviewed cutover

**ArchDmit's selected path is AUR/pacman:** `lmm-api-core-bin` and
`lmm-api-extensions-bin`, package-owned `/usr/bin/lmm-core` and
`/usr/bin/lmm-extensions`, and their packaged service units. Installing them must
not automatically start the new services or stop the old service. Use the
Nginx maintenance/switch tools here with that path. The `/opt` units, staging
store and `activate-component.sh` below are an **optional alternative**, not this
deployment's service entry points. Never mix `/usr/bin` package updates with a
service still executing an `/opt` binary. Read back `/proc/<MainPID>/exe` after
the explicitly authorized service start.

These are operator tools for a separately authorized site change. They do not
constitute a signed release, financial migration implementation, or production
qualification. **The current financial dry-run and identity-only migration do
not satisfy the cutover gate.** Do not manufacture completion receipts from them.

Use existing PostgreSQL, Nginx and systemd on the host. Only Core, optional Go
extensions and static Web are selected. No Kubernetes, build toolchain or new
resident deployment service belongs on the 1 GiB machine. Build off-host.

See [distribution identity](../../docs/release-architecture.md),
[native packages](../../packaging/linux/README.md),
[runtime paths](../../docs/filesystem-layout.md) and
[offline database roles](../postgres/README.md). This site-specific version store
is an alternative to installing package-owned `/usr/bin` files, not a change to
the native package layout. Do not mix package and version-store activation.

## Protect the public edge from hidden-file requests

`templates/web-location.conf` places a 404 guard at server scope before the SPA
fallback. On a host using an existing, separately managed public TLS server
block, apply only that server-level guard to each public service entry point
that serves or proxies this web application, ahead of server-level redirects.
Keep the existing root, upstreams, and routing blocks. Do not place the guard
inside `location /`: an explicit prefix route would not be covered there.

The guard covers nested `.git` and `.env` path segments and common
`.env` suffixes. It does not block `/.well-known/acme-challenge/`, normal
asset paths, or an argument containing a dotted filename. Test a candidate
configuration with `nginx -t` and check the actual HTTP status and normal
routes before activation. A source change does not alter a running host.

## Files and ownership

| Path | Purpose |
| --- | --- |
| `/opt/lmm/releases/<release.json SHA256>/core/` | Immutable verified Core archive contents |
| `/opt/lmm/releases/<release.json SHA256>/extensions/` | Optional independently selected Go contents |
| `/opt/lmm/releases/<release.json SHA256>/web/dist/` | Static Web, never uploads or secrets |
| `/opt/lmm/current/{core,extensions,web}` | Independent component links; explicit activation only |
| `/etc/nginx/lmm/site-mode.conf` | Server-scope symlink to reviewed active or maintenance snippet |
| `/etc/nginx/lmm/modes/` | Root-owned immutable snippets; existing TLS/server retained |
| `/etc/lmm.conf.d/` | Fixed operator TOML, preserved across software upgrades |
| `/var/lib/lmm/{core,extensions}/` | Separate persistent service state, never replaced by an archive |

All version-store/tool/review directories are root-owned and not group/other
writable. Service users can read their program but cannot modify it. Create the
static `lmm-core` and `lmm-extensions` users using the existing sysusers package
definitions; provision an IPC-only `lmm-rpc` group. The Core template uses this
primary group, extensions gain supplementary membership. Set Core
`rpc.shared_group_id` to its **actual numeric GID**, directory0750/socket0660;
private lock files and each service's separate secret files remain0600. No shared
group access to state or secrets. Without RPC, use the package's standalone unit.

The two templates reuse package sandboxing and graceful stop behavior. MemoryMax
is a ceiling, not measured usage: reserve memory for PG, Nginx and the OS, verify
actual total usage, and select feature admission before launch. No forced kill
or short stop timeout is an acceptable substitute for draining a funds operation.

Core and Go get different runtime users, database roles, private directories and
purpose-specific RPC credentials. Identity, commerce, payments, model proxy and
fixed-witness credentials are not interchangeable. Only enable configured
purposes with the independently reviewed runtime grants. Go receives extension
schema credentials, **never Core owner/runtime credentials**. TOML references
absolute secret files readable only by the intended service (0400/0600).
Do not echo secret contents or place URLs/tokens in process arguments.

## Staging, before downtime

1. Fix each actual component's source SHA, platform, archive SHA, version and
   provenance from a trusted build record. Preserve original source identities;
   do not relabel an old binary with today's HEAD. Portable archives remain
   `preview: true`; an independent operator source-build review can approve an
   exact private candidate without claiming a publisher signature or Release.
2. Write a local `lmm-native-artifact-plan-v1` JSON with `platform` and a
   `components` object keyed by selected `core`, `extensions`, `web`. Each item
   contains `archive` (local file path), `sha256`, `source_revision` (full SHA).
   Hash and independently review this plan. No deployment secrets in it.
3. Run on the build/review machine:

   ```sh
   python3 deployment/native/prepare.py stage \
     --plan "$ARTIFACT_PLAN" --plan-sha256 "$REVIEWED_PLAN_SHA256" \
     --output "$NEW_LOCAL_STAGE_DIRECTORY"
   ```

   It copies before verifying with the existing distribution verifier, then
   extracts only validated regular files. Existing output is refused. The
   printed digest identifies `release.json`; keep its component source/archive
   identity and file inventory. This is staging, not installation or activation.
4. Transfer that exact directory under its digest to the host version store.
   Re-run `prepare.py gate` below on host bytes; it checks the complete extracted
   file inventory. Provision the reviewed unit/config/account files separately.
   `gate` is standalone Python3.11+; `stage` needs this repository's distribution
   verifier and specification. Neither downloads anything.
5. Inspect and merge the **actual backed-up Nginx server**; do not read or publish
   unrelated backup secrets. Include `site-mode.conf` at server scope, pointing
   initially to a root-owned `active.conf`. Keep all current TLS/certificate
   renewal routes, method/URI semantics, streaming settings, security headers,
   OAuth discovery and Core/Go API routes. `web-location.conf` is only a static
   SPA example, not a replacement site config. Never expose private UDS APIs.
   Nginx must read static files but not service secrets.

   For the native console vhost, install the reviewed
   [management snippet](templates/native-management-locations.conf) as
   `/etc/nginx/lmm/native-management-locations.conf` and include that copy at
   server scope beside the existing Extensions settings routes:

   ```nginx
   include /etc/nginx/lmm/native-management-locations.conf;
   ```

   The same snippet sends public `GET` and `HEAD` requests for
   `/api/user-agreement`, `/api/privacy-policy`, and `/api/refund-policy` to Extensions. Keep each
   exact location once per server. If the site maintains these locations inline,
   merge the three blocks there when updating the vhost. Check all three paths with
   `?lang=zh-Hant` through the public hostname after reload.

   To let SSMCP publishers use the existing LMM account system, register a Web
   OAuth client with `https://<frontend-host>/ssmcp/oauth/identity/callback`
   as its callback. Configure that client and the LMM OpenID endpoints in
   Meter's `publisher_frontend.oidc` section. Use `openid` and LMM's native
   OAuth resource URL, and require the authorization response issuer.

   Include the [publisher routes](templates/ssmcp-publisher-locations.conf)
   at server scope with an operator-owned
   `/etc/nginx/lmm/ssmcp-publisher-upstream.conf` that sends those requests
   to the LMM installation's own Meter and configures transport trust. Preserve
   the original frontend Host through that hop. Configure the publisher and MCP
   resource URLs on the LMM frontend origin and use the LMM account issuer for
   authentication. Give the LMM relay its own state directory and signing keys.
   Older clients use the same discovery endpoint. The LMM root OAuth issuer and
   market MCP routes remain separate.

   For the mainland China SSMCP edition, deploy the Web artifact containing
   both `dist/index.html` and `dist/ssmcp-assets/index.html`. Load
   [the document map](templates/site-edition-http.conf) at HTTP scope and
   [the internal probes](templates/site-edition-locations.conf) in the public
   vhost. Configure `site-edition-core-upstream.conf` with the same Core
   upstream and authenticated client IP metadata used by public API traffic.
   Its `proxy_pass` must name the upstream without a URI suffix.

   Include [the SPA selection](templates/site-edition-spa.conf) at the named
   navigation fallback and at the exact `/index.html` location. The location
   for `/` must send directories to that fallback as well. Use
   `try_files $uri @lmm_canonical_spa;` to avoid a directory index taking
   another path. The selected HTML is private and must never be cached.

   Include [the Extensions gate](templates/site-edition-extensions.conf) in
   the locations serving full-site Extensions, including any separate public
   scripts or alternate API upstreams. Keep the exact public privacy and user
   agreement reads available through their reviewed legal routes. Leave the
   existing SSMCP Meter publisher, relay and discovery routes available.
   Every direct route to Core must forward the same verified client identity
   as the edition probes. Strip untrusted client-supplied location headers.

   After both origins serve both documents and the Extensions gate is in
   place, set `ssmcp_edition = true` under Core's `[network_access]`.
   Core can resolve geography from a local country MMDB via `geoip_database`
   or use the country resolved by the local ingress from its MMDB. For the
   ingress configuration, forward that country only with the authenticated
   edge metadata. The edition switch under **System Settings → Security →
   IP & Region Routing** takes effect when saved. Allow your trusted
   management IP with a specific `direct` rule above country rules if
   you administer the site from mainland China. Unresolved locations and
   visitors outside mainland China use the full site when the other rules allow
   access. Verify the full and SSMCP views on both origins before enabling
   the switch for users.

   Native plugin settings also use the dedicated
   [plugin locations](templates/native-plugin-settings-locations.conf).
   Include this file only in the native server block. RSS and HeroSMS
   settings are handled by Extensions. HumanGrant pages require
   `identity.humangrant_enabled` and the existing Core runtime grants for
   `core_humangrant`. Keep the same public Web origin and cookie handling.


   Scope this include to the native console server so the legacy domain keeps its
   existing routes. Preserve its ACL and `@lmm_extensions_backend`; confirm that
   `127.0.0.1:3101` is the selected Core listener. The snippet admits the EPay
   configuration getter, Core EPay management, and user access management with
   explicit methods and positive numeric IDs. Run `nginx -t` before a graceful
   reload, then compare the public management responses with their intended
   Core/Go backends. The isolated source check is
   `python3 -B deployment/native/test_management_routes.py`.

   On the native console vhost, install and include the
   [public rankings routes](templates/native-rankings-locations.conf) at server
   scope. They forward `/api/rankings` and `/api/rankings/users` to the existing
   `@lmm_extensions_backend`. The Web page stays at `/rankings`. The Go host
   needs the `community` module, Web compatibility, its own database, and the
   [Core read socket and purpose-specific credential](../../config/extensions.example.toml).
   After `nginx -t` and reload, request both APIs with `?period=week` through the
   public hostname and verify HTTP 200 with `success: true` and the respective
   `data.models` or `data.users` array.

   Plain-text assistant chat uses the existing Extensions history location. When
   `POST /api/assistant/chat` returns HTTP 202 with state `unknown`, `reserved`
   or `streaming`, the browser reads the original turn with
   `GET /api/assistant/conversations/{conversation_id}/turns/{client_turn_id}`.
   Both IDs come from the pending response. In the existing GET-only conversation
   history location, keep its method and upstream settings and replace its raw
   URI check with this guard.

   ```nginx
   if ($request_uri !~ "^/api/assistant/conversations/[1-9][0-9]{0,15}(?:[?].*|/turns/[A-Za-z0-9][A-Za-z0-9_.:-]{0,63})?$") { return 404; }
   ```

   After validating and reloading Nginx, send a GET without cookies or credentials
   to `/api/assistant/conversations/1/turns/edge-check` on the public host.
   HTTP 401 with JSON code `ASSISTANT_SESSION_REQUIRED` shows that the request
   reached the Extensions authentication handler. This check starts no chat or
   model call. An HTML 404 on that path calls for inspecting the matching Nginx
   location and its raw URI guard.

   The same native console server needs the
   [assistant browser snippet](templates/native-assistant-browser-locations.conf)
   for owner pages and confirmation links:

   ```nginx
   include /etc/nginx/lmm/native-assistant-browser-locations.conf;
   ```

   | Browser surface | Allowed methods | Core behavior |
   | --- | --- | --- |
   | `/api/user/auth/assistant/weekly-discounts` | GET, HEAD | Owner history; `before_week` is validated by Core. |
   | `/api/user/auth/assistant/weekly-discounts/{id}` | GET, HEAD, POST | Read the original decision or explicitly claim it. Document navigation opens `/weekly-discounts?id={id}`. |
   | `/api/user/auth/assistant/confirmations/ui.js` | GET, HEAD | Current confirmation script. |
   | `/api/user/auth/assistant/confirmations/{id}` and `/{id}/key` | GET, HEAD, POST | Original browser confirmation and private key reveal. |
   | `/api/user/assistant/confirmations/ui.js`, `/{id}`, and `/{id}/key` | GET, HEAD | Same-origin redirect to the current prefix. POST returns 405. |

   Every `{id}` is exactly 64 lowercase hexadecimal characters. The snippet
   checks the raw URI before forwarding, so encoded IDs, dot segments, extra
   suffixes and query parameters on individual decisions cannot become different
   requests through Nginx normalization. Adjacent authentication and Core paths
   retain the site's existing policy. The selected Core listener, `Host`,
   forwarded HTTPS scheme and client IP conventions match the management
   snippet. The original browser `Origin`, cookie and CSRF header pass through
   unchanged; Nginx never creates a user credential. Upstream retries and proxy
   caching are disabled for these private responses.

   The [Core browser router](../../services/core/src/assistant_tools_core/confirmation.rs)
   and [weekly browser handlers](../../services/core/src/assistant_tools_core/weekly/browser.rs)
   remain the authorization boundary. The weekly page uses same-origin JSON
   requests under the existing refresh-cookie path, and displays the server's
   `current_utc_week` when separating current and historical decisions. A page
   redirect cannot approve an action or issue a discount code. After an unknown
   claim outcome, the [owner page](../../apps/web/src/features/weekly-discounts)
   queries the same decision; it never automatically submits another claim.
   Private codes are held in page memory and cleared on page departure or a
   user/session change.

   Keep `/weekly-discounts` in the site's reviewed SPA fallback. Install both the
   matching Web route and Core handlers before exposing this include. Validate
   the merged server configuration with `nginx -t`. The isolated source check,
   `python3 -B deployment/native/test_assistant_browser_routes.py`, runs a local
   Nginx instance against synthetic HTTP stubs and checks URI, method and header
   forwarding. It does not verify the deployed network, browser cookie jar,
   PostgreSQL permissions or real Core authorization; those require the same
   reviewed deployment's end-to-end checks.
6. Explicitly initialize the **new, verified empty** database once using the
   separate offline owner TOML and `lmm-core --config /absolute/owner.toml init-db`.
   Provision exact reviewed runtime grants. Normal start/update never initializes
   or changes schema. Keep owner secrets outside network service configuration.
   Extension schema setup uses its separately reviewed offline installer; never
   connect Go to Core. Do not run init-db against an existing site database.

## Cutover, after migration is qualified

Stage everything first; estimate the maintenance interval from measured migration
work. Streaming backup while the old site writes is preparation, not a final
snapshot. The reviewed migration owner must implement the actual write fence,
worker/callback stop/drain, final boundary export, post-backup delta replay,
complete rights/funds/held balances reconciliation and recovery. These tools do
not supply that missing migration. Preserve every valid write and unknown outcome.

1. At the actual maintenance boundary, provide a future ISO8601 time with timezone:

   ```sh
   python3 deployment/native/prepare.py maintenance \
     --eta "$ACTUAL_RECOVERY_ETA" --output "$NEW_MAINTENANCE_CONF"
   ```

   It emits server-scope **503**, absolute HTTP-date `Retry-After`, `no-store` and
   a visible concrete ETA, never a200 maintenance page. Install the reviewed file
   as root into `/etc/nginx/lmm/modes/`. Update the ETA explicitly if it changes.
   `sh switch-nginx-mode.sh /etc/nginx/lmm/modes/<chosen>.conf` validates current
   config, atomically selects the snippet, validates candidate config, then asks
   for a graceful reload. A rejected config restores only the prior config link;
   a reload error requires readback before retry. Verify actual HTTPS503/header,
   static/API paths and worker state. There is no automatic Nginx restart.
2. Fence all legacy writers and drain in-flight requests/workers by the separately
   reviewed migration procedure. No new business writes may enter the old data
   after the final source boundary. Preserve old data and backup/recovery evidence.
3. Complete migration and reconciliation. Record the **actual completed results**, not self-test counts or this tool's
   schema check. Recheck
   the final source fence immediately before activation (maximum age15min).
4. Run the gate with the actual local activation record SHA (schema below), exact host
   name and a non-secret digest of the actual target database identity:

   ```sh
   python3 deployment/native/prepare.py gate --mode cutover \
     --release-dir "$HOST_RELEASE_DIRECTORY" --release-sha256 "$RELEASE_SHA256" \
     --evidence "$ACTIVATION_RECORD" --evidence-sha256 "$ACTUAL_RECORD_SHA256" \
     --host "$EXACT_HOST" --database-identity-sha256 "$TARGET_DATABASE_IDENTITY_SHA256" \
     --expected-source-commit "$EXPECTED_SOURCE_COMMIT"
   ```

   A `cutover` activation record must also contain
   `cutover_preflight: {path, sha256}` and
   `cutover_manifest: {path, sha256}`. The native gate reads those pinned
   `core-cutover-preflight.v1` result and requires
   `status=READY`/`safe_to_cutover=true`, a matching source commit and
   core/extensions archive digests, matching runtime artifact digests, and a
   strictly advancing writer epoch. It then compares every release provenance
   field with the canonical `release-manifest.v1` file. This prevents the
   native activation path from bypassing or splicing the release provenance
   gate. Update-only records do not use these cutover-only references.

5. `activate-component.sh` takes12 explicit positional parameters:
   `component candidate-directory release-sha activation-record record-sha host database-sha mode previous-directory previous-sha tool-directory expected-source-commit`.
   In cutover mode previous values may be `- -`. It re-runs the gate under an
   exclusive host lock, stops only the chosen modern service, waits for actual
   inactive/MainPID0, atomically selects the component, and starts it. Web changes
   only its link. The legacy service fence remains the migration owner's task.
   Keep maintenance selected throughout. No rollback to older software is provided.
6. As the actual service UID run the new Core `check-db` with runtime TOML, inspect
   the schema/authority result and process source/artifact identity. A timeout or
   mere listening socket is not success. Verify distinct-UID RPC with each enabled
   purpose and negative permissions, readiness, identity/setup, real configured
   business reads and non-spending acceptance. Check journals for secret leakage.
   Check Go and static Web separately. Model/payment disabled states remain disabled
   until their own authorized qualification; never make a paid probe as a healthcheck.
7. Only after independent acceptance, select `active.conf` through the same tested
   Nginx mode switch and read back real HTTPS and process versions. Keep final
   fence/migration receipts and exact old/new software identities. Configuration
   reload does not prove business functionality or zero dropped streams.

## Software-only updates

Keep the current database and every valid write. Never restore a backup, rerun
initialization, reset financial state or migrate schema as a software update.
Prepare a new immutable candidate off-host, carrying unchanged components with
their original identities. Changed components require strictly higher supported
semantic versions; same-version artifact replacement and downgrades are rejected.
Retain old immutable files for evidence; failure recovery uses a higher version.

Use `gate --mode update` with the previous release directory/digest and a fresh
activation record. The gate additionally requires equal before/after schema
digests and ordinary-startup-only evidence. If schema changes are required, stop
and obtain a separate qualified migration procedure. Only changed services are
stopped; a Go update must not restart Core or PG. Measure drain time and bound the
maintenance ETA honestly. Keep historical hashed Web assets available to existing
browser sessions using a separately reviewed append-only asset directory/route;
do not purge old assets when switching the SPA index. This example does not yet
implement that host-specific asset union and does not promise uninterrupted tabs.

## One activation record, no extra signature workflow

Staging needs only the real archive/source hashes, versions and configuration
checks. The final activation uses **one operator-written record of actual
results**, not a new signing service or a bundle of mandatory approval files.
A hash binds its bytes; it does not prove a publisher signature or migration truth.
Do not populate ready fields from a dry-run or assumed success.

Use `kind=lmm-native-activation-v1`, `status=ready`, `mode=cutover|update`, `host`,
`target_database_identity_sha256`, `release_sha256`,
`target_runtime_check_passed=true`, `all_valid_writes_preserved=true`, and
`configuration_sha256` mapping the fixed `/etc/lmm.conf.d/core.toml` and/or
`extensions.toml` for selected programs to their current file hashes. Web needs
no runtime configuration entry. The gate re-hashes actual files and full staged
payloads. Keep the actual command/result paths in this same record for audit;
they can be extra fields. Never include credentials.

Cutover additionally records:

- `cutover_preflight`: a private path and SHA-256 for the READY
  `core-cutover-preflight.v1` result. The referenced result must bind the
  staged Core/Extensions artifacts and runtime identity to the same source
  commit and a monotonic writer epoch.
- `cutover_manifest`: a private path and SHA-256 for the canonical
  `release-manifest.v1`; every provenance field must equal the pinned
  preflight release block.

Build that file from a reviewed release block without hand-editing its field
set:

```sh
python3 scripts/build-release-manifest.py \
  --input /absolute/private/release-block.json \
  --output /absolute/private/release-manifest.json \
  --expected-source-commit "$EXPECTED_SOURCE_COMMIT"
```

The output is deterministic, mode 0600, and refuses unknown fields, mismatched
runtime artifacts, non-monotonic epochs and output replacement.
- `backup`: actual `sha256` and `restore_verified=true`.
- `migration`: `status=completed`, `unresolved_count=0`,
  `financial_reconciliation_passed=true`, `source_final_boundary_sha256`.
- `final_fence`: `writes_fenced=true`, `active_writers=0`,
  `legacy_workers_stopped=true`, timezone-aware `observed_at` within15min,
  and the **same** `source_final_boundary_sha256`.

Update instead records `previous_release_sha256` and `schema` with equal64hex
`before_sha256`/`after_sha256` and `ordinary_startup_only=true`. Actual process
checks still matter: timeout is never a passed schema/permission observation.

No fabricated ready example is shipped. The gate checks recorded facts and file
identity, not the database itself. Missing real backup, complete migration,
post-backup write preservation, reconciliation or final fence means no cutover.
Independent business acceptance remains required by the project, without creating
an extra manual signing workflow merely to stage files.

## Local checks and remaining host acceptance

`python3 -B deployment/native/test_prepare.py` exercises only synthetic local
files/negative gates. `sh -n` checks both scripts. Validate systemd directives with
`systemd-analyze verify` on the target installation and Nginx with `nginx -t` after
merging the actual existing server. These checks do not operate the production
database, prove migration or independently accept this newly developed tooling.
