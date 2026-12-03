# Console public content settings

Core exposes the effective settings through `GET /api/option/`. Its
`capabilities.writable_keys` is the write contract: currently `Notice`,
`Announcements`, `console_setting.announcements`, `USDExchangeRate` and
`IPAccessRoutingRules`. The two announcement keys refer to the same content.
The exchange rate is display-only. Network rules use the shared native validator;
see [region and IP access control](network-access.md) for their scope and exact
75-to-76 upgrade. Core91 also exposes `RegisterEnabled`,
`PasswordRegisterEnabled`, `OAuthRegisterEnabled` and
`RegistrationDisabledMethods` when the registration policy functions are granted.
`partial=true` remains explicit; host TOML, credentials,
financial policy and unsupported settings are not writable through this API.

`PUT /api/option/` accepts one string value. `POST /api/option/bulk` accepts a
`values` string map and optional `expected_values` for compare-and-save;
`POST /api/option/validate` checks the same input without saving. Announcement
content is validated as structured JSON before storage. Unsupported keys return
`SYSTEM_OPTION_NOT_WRITABLE`; they are never silently accepted.

Writes require a current superadmin Session. API Keys, lower platform levels,
expired or revoked credentials cannot save content. Authorization remains locked
through the transaction. Changes to both announcement aliases, their revisions
and `console.options.update` audit records commit together. A failed audit rolls
back all content changes. Saving an identical value changes neither its revision
nor its audit history. A conflicting expected value returns
`SYSTEM_OPTIONS_CONFLICT` without a partial update.

In **System Settings → Basic Authentication**, save the site registration switch,
email registration, OAuth registration and the individual configured OAuth
channels. Changes apply to new registration requests on every Core node using
the same database as soon as the transaction commits. Existing accounts can
still use their configured sign-in methods. The options API takes lowercase
booleans as strings and a comma-separated list of blocked OAuth selectors.
Individual federated providers use `federated:<id>`.

Before the first saved change, the deployment configuration supplies the
registration defaults. Enabling email registration in the console requires a
working configured email verification service. Configure that service on each
Core node that handles registration. The existing-site owner upgrade
`core-registration-options-v1` advances Core90 to Core91 and keeps the current
default policy until an administrator saves a change.

A failed COMMIT acknowledgement returns HTTP 503 / `SYSTEM_OPTIONS_COMMIT_UNKNOWN`.
This does not prove rollback. Read the current content before explicitly deciding
whether to save again; do not automatically replay a changed request. A read of
matching content does not identify which request committed it.

The database runtime role is the trusted Core application identity. It has no
direct write privilege on `core_console.options`; it executes owner-controlled,
fixed-search-path functions restricted to their supported keys. Network rules
have a separate fixed-key writer, `core_console.write_ip_access_rules(text)`.
The registration writer stores one policy atomically and uses the same
transaction lock as account creation. Core enforces HTTP authorization,
content validation and actor audit in the same transaction. These
functions do not independently authenticate a browser actor or guarantee actor
audit for a direct SQL call by that trusted role. Browser callers receive no
database credential. Neither the functions nor this trust boundary authorize
host configuration or financial mutations.

Fresh installation creates the functions and immutable owner-only Console
revision metadata. Ordinary startup performs no DDL and rejects mismatched
schema or runtime privileges. A new installation is not an upgrade procedure
for existing data. The historical v1 receipt retains its original predecessor
contract; do not change its identity v5 / 26-component contract to manufacture
an identity v6 / 27-component upgrade. Existing-site migration, continuous
write fencing and recovery need their own verified procedure.

Historical source, input hashes, failed attempts and acceptance scope remain in
the [fixed parent record](https://github.com/TokenNotIncluded/lmm-api/blob/8f11ef82ac3a20e33406f2cc7478b419e74bfbe6/STATUS.md).
Current work is tracked only in [architecture progress](progress.md). Router tests,
actual Core HTTP tests, browser acceptance and existing-site upgrades are separate results.
