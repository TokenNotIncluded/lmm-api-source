# Core funding for the Git store

The Git store keeps products, stock, redemption vouchers, orders and encrypted delivery records in its private Git repository. Core remains the authority for user identity, wallet balances, payment evidence and platform fees. A Git commit cannot create credits, and a browser cannot mark an order paid. The host joins these two durable systems by submitting a frozen order to the independent `lmm.core.v1.CoreGitStore` service. The original Commerce service and its historical tables keep their existing contracts. See the [RPC definition](../contracts/proto/lmm/core/v1/git_store.proto), [funding implementation](../services/core/src/commerce/git_store.rs) and [database guards](../services/core/schema/git_store.sql).

## Payment behavior

The first release supports account balance and seller-configured EPay. Existing platform payment channels remain balance recharge channels. The shop does not describe those recharge channels as direct order payments.

| Method | Before delivery | Evidence that permits delivery | After durable Git delivery |
| --- | --- | --- | --- |
| `balance` | Core reserves the buyer's full order amount. | Core returns the original successful reservation receipt. | Core consumes that reserve once, credits the seller's wallet with the net amount, and credits the platform wallet with the fee. |
| `seller_epay` | Core reserves only the seller's fee, under the seller's standing authorization. | Core verifies the original EPay signature and the frozen merchant, trade reference, payment type, successful status and exact native amount. | Core consumes the original seller fee reserve and credits the platform. The provider's principal never becomes a Core wallet credit. |
| Redemption voucher | GitStore atomically consumes the voucher and allocates its stock. | The voucher's own recorded authority. | No Core purchase charge is created for that redemption. |

Wallet amounts are integer credits. For gross amount `G` and configured fee basis points `B`, Core computes `fee = floor(G * B / 10000)` using a wider integer intermediate, then `seller = G - fee`. A 200-credit fixture purchase with 500 basis points therefore pays 190 credits to the seller and 10 to the platform. This fixture rate is not a production default. Seller proceeds enter the existing spendable wallet; this service has no withdrawal operation. The [ledger capture implementation](../services/core/schema/git_store.sql) merges shared accounts before posting, including self-purchases and a seller who is also the platform account.

For EPay, the seller chooses an integer `credits_per_minor`. The quote freezes `provider_amount_minor = ceil(G / credits_per_minor)` and `provider_currency = CNY`, alongside the credits, fee and merchant version. The buyer sees that native amount before accepting the quote. This conversion does not use floating point. Core reuses the existing [EPay signer and verifier](../services/core/src/payments/providers.rs); the [narrow goods adapter](../services/core/src/payments/git_store_epay.rs) does not invoke the balance top-up path.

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

Install the explicit Core93 component before mounting the service. Use the normal restricted runtime role and the existing Commerce/charging grants, then enable the new `enable_git_store` block in [grant-core-runtime.sql](../deployment/postgres/grant-core-runtime.sql). The new block grants only the named table operations and mutable columns. Runtime cannot delete, truncate or alter the immutable facts, and cannot access the owner-only upgrade receipt. Startup checks those effective privileges. [revoke-core-runtime.sql](../deployment/postgres/revoke-core-runtime.sql) removes the new authority while retaining history. Set both `enable_commerce=true` and `enable_git_store=true` when using this deployment script: the Commerce flag enables the shared charging grants; the GitStore flag grants only the new component. GitStore startup independently checks the budget reads, external-consumption insert and row-lock privilege, and the ledger/budget function calls, so a GitStore-only RPC configuration fails before serving if those prerequisites are missing.

The host must expose the current seller's actual available methods. `GetGitStorePaymentMethods` requires a current user, takes the seller ID, and returns balance plus `seller_epay` only when that seller's current configuration is complete, enabled, decryptable and authorized for the current policy. The disabled service exposes no new funding methods.

## HTTP bridge

`GET /api/git-store/merchant/payment` returns the current seller's public configuration: revision, enabled state, merchant ID, endpoint, payment type, currency, integer rate and order cap, `key_configured`, `fee_authorized`, current fee basis points and method ID. `PUT` requires the expected revision and current seller session. A missing or empty `secret_key` retains the current key; an outdated revision is a conflict. A disable request needs no new fee grant.

The EPay notify endpoint accepts the original bounded URL-encoded body. The host strictly extracts `out_trade_no=gitstore_<64 lowercase hex>` and the exact `sign` field, then sends the body and signature to `AdmitGitStoreEpay`. Only the returned successful Core receipt may enter GitStore's trusted payment-confirmation path. The raw callback, secret and checkout URL are not application logs. Core admits at most 32 KiB of callback bytes and 2 KiB of signature bytes, records the verified facts immutably, and rejects reuse of the same provider transaction for another order.

## Exact schema capture and upgrade

The new component is appended as number 93; the published bytes of components 1–92 remain unchanged. The offline procedure is `core-git-store-v1`. It uses the existing [offline upgrade controls](upgrade-offline.md), verifies the exact predecessor, preserves existing rows, sequence state and privileges, and writes the owner-only `core_meta.git_store_upgrades` receipt. Service startup does not perform this upgrade.

Current acceptance includes five measured catalogs: the base installation, relay billing, relay billing with public profile, relay billing with the old Store integration, and the combined public-profile/Store variant. Each optional predecessor maps to one captured successor. No old Core92 catalog is used as a Core93 startup substitute.

Run [capture-core-git-store-target.py](../scripts/capture-core-git-store-target.py) only in its GitHub-hosted PostgreSQL 18 fixture. It runs the actual binary's `schema-manifest`, checks the exact 92-component prefix, then creates separate SQLx-owned databases to measure each predecessor and successor. It verifies preservation and the compiled optional SQL hashes before proposing these three files:

- `services/core/src/core_schema/upgrade/fresh70_target.json`
- `services/core/src/core_schema/upgrade/git_store_target.json`
- `services/core/src/core_schema/upgrade/git_store_optional_targets.json`

The historical `fresh70_target.json` filename remains the current-install target file. Review the captured manifest, five records and the three-file patch together. Null or fabricated pins are not release inputs. The capture script never edits a SQL component, grant, database receipt or runtime source to make a hash match.

## Acceptance evidence

The PostgreSQL suite exercises exact gross/net/fee accounting, concurrent authorization, idempotent completion, insufficient-funds recovery, expired quotes, wrong actors and API keys, immutable facts, credential secrecy, merchant revision and identity-generation changes, verified old-version callbacks, and duplicate provider transactions. RPC unit tests cover independent credentials, duplicate metadata, protocol mismatch and bounded concurrency. Existing Commerce, fresh-install and relay tests remain part of the capture job's `--verify` phase.

The opt-in browser gate uses `BROWSER_GIT_STORE=true` with the existing real Web build, Go host, Core HTTP listener, private Core RPC socket and a disposable PostgreSQL database. It publishes text, a file and three unique stock items; redeems a voucher; buys with balance; configures EPay in the seller UI; then verifies a pending external order through a signed synthetic provider callback. Repeated callbacks and downloads must preserve the same delivery. Rust independently checks every ledger entry: a 200-credit balance order yields `buyer -200, seller +190, platform +10`, and the external order yields `buyer 0, seller -10, platform +10`. The synthetic provider fixture demonstrates the verification path; it does not represent a real collected payment. See the [browser fixture](../services/core/src/channel_http/git_store_browser_fixture.rs) and [browser scenario](../tests/console/browser_acceptance/gitstore.mjs).
