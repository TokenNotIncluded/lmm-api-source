# Core funding for the Git store

The Git store keeps products, stock, redemption vouchers, orders and encrypted delivery records in its private Git repository. Core remains the authority for user identity, wallet balances, payment evidence and platform fees. A Git commit cannot create credits, and a browser cannot mark an order paid. The host joins these two durable systems by submitting a frozen order to the independent `lmm.core.v1.CoreGitStore` service. The original Commerce service and its historical tables keep their existing contracts. See the [RPC definition](../contracts/proto/lmm/core/v1/git_store.proto), [funding implementation](../services/core/src/commerce/git_store.rs) and [database guards](../services/core/schema/git_store.sql).

## Payment behavior

The first release supports account balance and seller-configured EPay. Existing platform payment channels remain balance recharge channels. The shop does not describe those recharge channels as direct order payments.

| Method | Before delivery | Evidence that permits delivery | After durable Git delivery |
| --- | --- | --- | --- |
| `balance` | Core reserves the buyer's full order amount, preserving its ordinary and sales-credit sources. | Core returns the original successful reservation receipt. | Core consumes that reserve once, credits the seller's consumption-only balance with the net amount, and credits the platform with the fee under the source rules below. |
| `seller_epay` | Core reserves only the seller's fee, under the seller's standing authorization. | Core verifies the original EPay signature and the frozen merchant, trade reference, payment type, successful status and exact native amount. | Core consumes the original seller fee reserve and credits the platform. The provider's principal never becomes a Core wallet credit. |
| Redemption voucher | GitStore atomically consumes the voucher and allocates its stock. | The voucher's own recorded authority. | No Core purchase charge is created for that redemption. |

Wallet amounts are integer credits. For gross amount `G` and configured fee basis points `B`, Core computes `fee = floor(G * B / 10000)` using a wider integer intermediate, then `seller = G - fee`. A 200-credit fixture purchase with 500 basis points therefore pays 190 credits to the seller and 10 to the platform. This fixture rate is not a production default. Core94 records the seller's net proceeds as consumption-only sales credit. The [current source-aware ledger](../services/core/schema/git_store_sales_credit.sql) merges shared accounts before posting, including self-purchases and a seller who is also the platform account.

For EPay, the seller chooses an integer `credits_per_minor`. The quote freezes `provider_amount_minor = ceil(G / credits_per_minor)` and `provider_currency = CNY`, alongside the credits, fee and merchant version. The buyer sees that native amount before accepting the quote. This conversion does not use floating point. Core reuses the existing [EPay signer and verifier](../services/core/src/payments/providers.rs); the [narrow goods adapter](../services/core/src/payments/git_store_epay.rs) does not invoke the balance top-up path.

## Consumption-only sales credit

The Core94 component adds `sales_credit` and `sales_reserved` alongside the existing `wallet` and `reserved` buckets. It replaces the controlled ledger functions without changing their signatures or granting runtime table-write authority. Existing immutable journals, balances and operation receipts are preserved; historical ordinary balances are not retroactively reclassified.

| Source | Available use | Reservation and compensation |
| --- | --- | --- |
| Ordinary `wallet` | Existing consumption, transfers and original-top-up refund rules | Uses `reserved`; unused funds and refunds retain their ordinary source and existing debt rules |
| `sales_credit` | Authorized model, subscription, shop, tool-market and bounty consumption | Uses `sales_reserved`; unused funds and refunds return as sales credit |
| Either held bucket | Unavailable for another payment or transfer | Only the original authorized capture, release or compensation can consume it |

Eligible consumption uses sales credit first, then ordinary funds. The source split is recorded in immutable entries rather than a caller-supplied flag or mutable income counter. An unknown scope, a transfer, an administrator's ordinary-wallet adjustment or a top-up refund cannot debit sales credit. A verified provider refund that already happened can restore the existing ordinary debt, but never consumes sales credit. Later sales do not repay that debt. Ordinary incoming funds retain their existing debt-repayment behavior.

Consumption that pays another account preserves the restricted part at the recipient. For split payments, the consumed restricted amount first covers the fee portion; the remainder follows the seller proceeds. GitStore net sale proceeds are always sales credit, even when the buyer paid entirely with ordinary funds. The routing combines shared payer, seller and platform accounts before posting, so an account cannot remove the restriction through its own fee leg.

Partial captures return unused sources separately. Repeated partial refunds derive their remaining source allocation from the original capture and its immutable refund children. The existing Commerce `post_refund_delta` port also preserves sources when refunding a paid hold, capturing its remainder, or refunding a settled order. A seller with enough total balance but insufficient ordinary funds cannot substitute later sales credit for an original ordinary refund component. The existing pending/retry behavior retains the original request until that component is available.

`spendable_units` and the existing browser spendable projection include both available sources; `reserved_units` includes both held sources. `sales_credit_units` identifies the restricted amount and `transferable_units` identifies ordinary funds. The wallet HTTP adapter exposes `transferable_credits`; the transfer form uses that field for its displayed balance and submission limit. Complete historical four-bucket wallets read with zero sales credit, while the controlled open/post functions create both new buckets together when needed. Readers reject incomplete bucket sets.

The limit applies to postings under Core94. A deployment that previously accepted GitStore revenue under Core93 must account for that already mixed balance separately; the migration does not infer ownership of spent historical funds. See the [sales-credit ledger tests](../services/core/tests/git_store/sales_credit.rs), [actual top-up refund tests](../services/core/tests/payments/sales_credit.rs) and [Commerce partial-refund tests](../services/core/tests/commerce/sales_credit.rs).

## Frozen commands and recovery

A quote binds product ID, title, buyer, seller, quantity, gross credits, payment method, fee policy, platform account and, for EPay, merchant configuration and native amount. It expires after five minutes. The host adds the order ID and creation time, then preserves the exact JSON bytes used for authorization. Later calls must carry the same object and byte hash. Changing the payer, price, seller, fee, method or quotation under an accepted order ID is a conflict.

The host commits the order and stock reservation before asking Core to authorize payment. A definite failure before any accepted hold, such as insufficient balance, an expired quote or unavailable merchant consent, becomes a durable `rejected` receipt. Querying the same frozen command returns that rejection, even after a subsequent recharge; a new purchase needs a new quote and order ID. A caller with the wrong current identity cannot write a rejection into another buyer's order. These cases are covered by the [PostgreSQL acceptance tests](../services/core/tests/git_store.rs).

A timeout, unavailable database or missing query result remains unknown. The worker queries the original command instead of authorizing another charge or releasing its stock. A `pending` external checkout grants no delivery. After a verified successful payment, GitStore commits the delivery, and `CompleteGitStore` consumes the original hold with a 64-character delivery reference. Repeating that completion with the same reference returns its original settlement; a changed reference is rejected.

An external checkout is not cancelled merely because time passed or the browser closed. Its fee reserve remains pending until a provider fact resolves it. This version exposes no external cancellation or withdrawal operation. Disabling a seller's payment method stops new checkouts while retaining the encrypted merchant version required to verify an earlier checkout.

## Seller authorization and credential custody

Only the current seller's session may configure that seller's payment method. A buyer cannot supply a seller ID to authorize a fee debit. Enabling the method requires an explicit `authorize_fee` choice and `accepted_fee_basis_points` equal to the displayed Core policy. The authorization freezes the seller's current identity generation and a maximum gross amount per order. A policy or identity-generation change stops new checkouts until the seller authorizes the current terms again. At most 32 pending external orders per seller may hold fees concurrently. See [merchant authorization and versioning](../services/core/src/commerce/git_store/merchant.rs).

Each accepted merchant configuration creates an immutable version. Core encrypts the EPay secret with AES-256-GCM, using a fresh nonce and authenticated context containing the native seller account and version. A mutable head points to the currently enabled version. Checkout and callback verification use the version frozen into their order, so rotating or disabling the current configuration does not invalidate already accepted payments.

The credential root is a separate, stable, nonzero raw 32-byte file with mode `0400` or `0600`. It must not equal the platform age identity root; configuration rejects that reuse. Core derives its encryption key with HKDF-SHA256 under its own domain. Root keys and decrypted merchant secrets have zeroizing ownership. No read DTO returns the secret or a masked fragment. Back up the credential root with the database and retain it across restarts: replacing it prevents decryption of historical merchant credentials.

Age identities use their own permanent platform root. `CoreControl.AuthorizeResponse.age_public_key` returns the current active user's public recipient, or an empty value when age identities are unconfigured. The host uses that authoritative result rather than accepting an arbitrary recipient from a browser. Core's private read-only identity RPC loads the same root as its HTTP identity store. Private age keys are not part of this response. See [identity custody](core-identity.md) and the [control protocol](../contracts/proto/lmm/core/v1/control.proto).

## Configuration and runtime grants

GitStore funding is disabled when `[git_store]` is absent. To enable it, reference an explicit policy file and a separate service credential from the main Core configuration:

```toml
[git_store]
config_file = "/etc/lmm.conf.d/core-git-store.toml"
token_file = "/etc/lmm.conf.d/secrets/core/git-store-token"
```

The policy file requires version 1, `platform_account`, `fee_basis_points`, `credential_key_file`, `epay_notify_url` and `epay_return_url`. There is no inferred fee or default platform beneficiary. For a personal account, `platform_account.id` means the immutable user ID; for a team it means the team ID. Core resolves the corresponding active native ledger account. Callback and return URLs are deployment-owned HTTPS URLs. The [policy template](../config/core-git-store.example.toml) leaves the required values commented until the operator supplies the reviewed policy.

The service credential must be distinct from identity transport, payments, ordinary Commerce, advertisements, check-in rewards, tool-market and ingress credentials. Every GitStore RPC requires it and protocol major 1. User-facing methods additionally require the current user's session credential. Completion, query and EPay admission are private service operations. They do not accept caller-selected ledger entries, a `paid` boolean or a caller-constructed receipt.

Install the explicit Core93 and Core94 components before mounting the service. Use the normal restricted runtime role and the existing Commerce/charging grants, then enable the `enable_git_store` block in [grant-core-runtime.sql](../deployment/postgres/grant-core-runtime.sql). The block grants only the named table operations and mutable columns. Runtime cannot delete, truncate or alter the immutable facts, and cannot access the owner-only upgrade receipt. Startup checks those effective privileges. [revoke-core-runtime.sql](../deployment/postgres/revoke-core-runtime.sql) removes the new authority while retaining history. Set both `enable_commerce=true` and `enable_git_store=true` when using this deployment script: the Commerce flag enables the shared charging grants; the GitStore flag grants only the new component. GitStore startup independently checks the budget reads, external-consumption insert and row-lock privilege, and the ledger/budget function calls, so a GitStore-only RPC configuration fails before serving if those prerequisites are missing.

The host must expose the current seller's actual available methods. `GetGitStorePaymentMethods` requires a current user, takes the seller ID, and returns balance plus `seller_epay` only when that seller's current configuration is complete, enabled, decryptable and authorized for the current policy. The disabled service exposes no new funding methods.

## HTTP bridge

`GET /api/git-store/merchant/payment` returns the current seller's public configuration: revision, enabled state, merchant ID, endpoint, payment type, currency, integer rate and order cap, `key_configured`, `fee_authorized`, current fee basis points and method ID. `PUT` requires the expected revision and current seller session. A missing or empty `secret_key` retains the current key; an outdated revision is a conflict. A disable request needs no new fee grant.

The EPay notify endpoint accepts the original bounded URL-encoded body. The host strictly extracts `out_trade_no=gitstore_<64 lowercase hex>` and the exact `sign` field, then sends the body and signature to `AdmitGitStoreEpay`. Only the returned successful Core receipt may enter GitStore's trusted payment-confirmation path. The raw callback, secret and checkout URL are not application logs. Core admits at most 32 KiB of callback bytes and 2 KiB of signature bytes, records the verified facts immutably, and rejects reuse of the same provider transaction for another order.

## Exact schema capture and upgrade

The order-funding component remains number 93, with its published SQL and target files unchanged. Its offline procedure `core-git-store-v1` upgrades the exact Core92 predecessor to Core93 and records `core_meta.git_store_upgrades`. The appended component 94 adds the consumption-only source rules. Its separate procedure `core-git-store-sales-credit-v1` upgrades the exact Core93 predecessor and records the owner-only `core_meta.git_store_sales_credit_upgrades` receipt.

Both stages use the existing [offline upgrade controls](upgrade-offline.md), preserve existing rows, sequence state and function privileges, and require the exact reviewed predecessor. A Core92 installation executes both explicit stages; Core93 executes only the second. Current startup accepts only its matching Core94 target. A historical Core93 upgrade may complete correctly while the current binary still refuses to serve until the Core94 stage completes. Service startup never performs DDL.

The current target is accepted only after measuring five PostgreSQL catalogs: base, relay billing, billing with public profile, billing with old Store, and the combined profile/Store variant. Every optional Core93 predecessor maps to its own Core94 successor. The first 93 component bytes are fixed; the migration adds constraints and replaces reviewed functions without reclassifying any existing account balance.

Run [capture-core-git-store-sales-credit-target.py](../scripts/capture-core-git-store-sales-credit-target.py) only in its GitHub-hosted PostgreSQL 18 fixture. The script runs the actual binary's `schema-manifest`, verifies the exact 93-component prefix, then creates separate SQLx-owned databases to measure each predecessor and successor. It checks data preservation and the compiled optional SQL hashes before proposing only these files:

- `services/core/src/core_schema/upgrade/fresh70_target.json`
- `services/core/src/core_schema/upgrade/git_store_sales_credit_target.json`
- `services/core/src/core_schema/upgrade/git_store_sales_credit_optional_targets.json`

The historical `fresh70_target.json` filename remains the current-install target file. Review the captured manifest, five records and the three-file patch together. Null or fabricated pins are not release inputs. The capture script never edits a SQL component, grant, database receipt or runtime source to make a hash match. The original Core93 target files and capture implementation remain historical inputs; the current Core94 capture does not rewrite them. The [offline upgrade tests](../services/core/tests/git_store_upgrade.rs) exercise the full 92 → 93 → 94 chain for all five catalogs, including unsafe-default-ACL rollback and replay.

## Acceptance evidence

The PostgreSQL suite exercises exact gross/net/fee accounting, concurrent authorization, idempotent completion, insufficient-funds recovery, expired quotes, wrong actors and API keys, immutable facts, credential secrecy, merchant revision and identity-generation changes, verified old-version callbacks, and duplicate provider transactions. RPC unit tests cover independent credentials, duplicate metadata, protocol mismatch and bounded concurrency. Existing Commerce, fresh-install and relay tests remain part of the capture job's `--verify` phase.

The browser also opens the authenticated buyer's actual profile account tab. It compares the visible read-only age key with the current-user HTTP response, clicks the real copy button and reads the browser clipboard back after clearing it. The clipboard must contain exactly that public key, and the response, rendered page and browser storage must contain no age private-key material. Desktop and mobile profile screenshots supplement the shop screenshots; this does not qualify every unrelated profile module.

The opt-in browser gate uses `BROWSER_GIT_STORE=true` with the existing real Web build, Go host, Core HTTP listener, private Core RPC socket and a disposable PostgreSQL database. It publishes text, a file and three unique stock items; redeems a voucher; buys with balance; configures EPay in the seller UI; then verifies a pending external order through a signed synthetic provider callback. Repeated callbacks and downloads preserve the same delivery. It also replenishes stock, rejects a repeated sold code and checks desktop/mobile dialog bounds.

Rust reads back ordinary and restricted ledger entries separately. A 200-credit ordinary balance purchase produces buyer ordinary `-200`, seller sales credit `+190`, platform ordinary `+10`. The subsequent external order consumes seller sales credit `-10` as its fee and preserves platform sales credit `+10`. Final ordinary balances are buyer `800`, seller `0`, platform `10`; sales balances are `0`, `180`, `10`. Both held buckets are zero. There are two funded orders and four funding journals, no voucher charge, and no minted external principal. The synthetic provider fixture demonstrates the verification path; it does not represent a real collected payment. See the [browser fixture](../services/core/src/channel_http/git_store_browser_fixture.rs), [browser scenario](../tests/console/browser_acceptance/gitstore.mjs) and source-bound results in [project progress](progress.md).
