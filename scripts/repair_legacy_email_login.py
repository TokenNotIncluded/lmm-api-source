#!/usr/bin/env python3
"""Restore password login aliases omitted by an identity-only legacy import.

Run with local PostgreSQL peer credentials and the original legacy user store.
Preview first, then pass its plan digest to --apply-plan. Mailbox ownership is
still unverified. Only the existing password may authenticate an imported alias. Privileged
accounts must already be active with password login enabled and a matching
legacy role.
"""

import argparse
import json
import re
import subprocess


def psql(database, script, **variables):
    command = ["psql", "-XqAt", "-v", "ON_ERROR_STOP=1", "-v", "VERBOSITY=terse", "-d", database]
    for name, value in variables.items():
        command.extend(("-v", f"{name}={value}"))
    return json.loads(subprocess.run(command, input=script, text=True, check=True,
                                     stdout=subprocess.PIPE).stdout)


def source_aliases(database, schema):
    return psql(database, r"""
BEGIN READ ONLY;
SET LOCAL statement_timeout = '10s';
WITH mail AS (
    SELECT id, username, email, status, deleted_at, role,
           password ~ '^\$2[aby]\$(0[4-9]|1[0-6])\$[./A-Za-z0-9]{53}$' AS has_password,
           lower(btrim(email) COLLATE "C") AS email_key,
           count(*) OVER (PARTITION BY lower(btrim(email) COLLATE "C")) AS owners
    FROM :"legacy_schema".users
    WHERE btrim(email) <> ''
)
SELECT jsonb_build_object(
    'password_login', EXISTS (SELECT 1 FROM :"legacy_schema".options
        WHERE key = 'PasswordLoginEnabled' AND value = 'true'),
    'aliases', COALESCE(jsonb_agg(jsonb_build_object(
        'user_id', id, 'username', username, 'email', email, 'email_key', email_key,
        'platform_role', CASE role WHEN 1 THEN 'user' WHEN 10 THEN 'admin' WHEN 100 THEN 'superadmin' END)), '[]'))
FROM mail
WHERE owners = 1 AND status = 1 AND deleted_at IS NULL AND role IN (1, 10, 100) AND has_password;
ROLLBACK;
""", legacy_schema=schema)


TARGET_PLAN = """
CREATE TEMP TABLE email_login_plan ON COMMIT DROP AS
SELECT p.user_id, s.email_key
FROM jsonb_to_recordset((SELECT convert_from(decode(payload, 'hex'), 'UTF8')::jsonb
                         FROM legacy_email_input))
    AS s(user_id bigint, username text, email text, email_key text, platform_role text)
JOIN core_identity.user_profiles p ON (p.user_id, p.username, p.email) = (s.user_id, s.username, s.email)
JOIN core_identity.users u ON u.id = p.user_id
JOIN core_identity.accounts a ON a.id = u.personal_account_id
JOIN core_identity.password_logins l ON l.user_id = p.user_id
JOIN core_identity.developer_access d ON d.user_id = p.user_id
JOIN core_migration.import_runs i ON i.migration_id = :'identity_import'
WHERE i.manifest->>'scope' = 'identity-only'
    AND split_part(d.source_reference, ':', 1) = 'legacy'
    AND split_part(d.source_reference, ':', 2) = i.source_archive_sha256
    AND u.platform_role = s.platform_role AND u.active AND a.active AND a.kind = 'personal'
    AND l.login_name = 'legacy-' || p.user_id
    AND p.password_login_allowed AND NOT p.email_login_allowed AND p.email_version = 0
    AND NOT EXISTS (SELECT 1 FROM core_identity.email_addresses e
        WHERE e.user_id = p.user_id OR e.email_key = s.email_key)
    AND NOT EXISTS (SELECT 1 FROM core_identity.user_profiles other
        WHERE other.user_id <> p.user_id AND (
            lower(btrim(other.email) COLLATE "C") = s.email_key OR
            lower(other.username COLLATE "C") = s.email_key));

CREATE TEMP TABLE email_login_receipt ON COMMIT DROP AS
SELECT count(*) AS candidates, encode(sha256(convert_to(jsonb_build_object(
    'system', (pg_control_system()).system_identifier, 'database', current_database(),
    'database_oid', (SELECT oid FROM pg_database WHERE datname = current_database()),
    'import', :'identity_import', 'rows', jsonb_agg(to_jsonb(p) ORDER BY p.user_id)
)::text, 'UTF8')), 'hex') AS plan_digest
FROM email_login_plan p;
"""


TARGET_APPLY = """
SELECT set_config('lmm.email_alias_plan', :'apply_plan', true) AS ignored \\gset
DO $$
DECLARE expected_count bigint; changed_count bigint;
BEGIN
    SELECT candidates INTO expected_count FROM email_login_receipt
    WHERE plan_digest = current_setting('lmm.email_alias_plan');
    IF expected_count IS NULL OR expected_count = 0 THEN
        RAISE EXCEPTION 'legacy email alias plan changed or is empty';
    END IF;

    INSERT INTO core_identity.email_addresses (email_key, user_id, state, email_version)
    SELECT email_key, user_id, 'legacy_unverified', 0 FROM email_login_plan;

    UPDATE core_identity.user_profiles p SET email_login_allowed = true
    FROM email_login_plan s WHERE p.user_id = s.user_id;
    GET DIAGNOSTICS changed_count = ROW_COUNT;
    IF changed_count <> expected_count THEN
        RAISE EXCEPTION 'legacy email alias update count mismatch';
    END IF;
END $$;
"""


def is_mailbox(key):
    local, _, domain = key.partition("@")
    return (len(key) <= 254 and 1 <= len(local) <= 64
            and not local.startswith(".") and not local.endswith(".") and ".." not in local
            and re.fullmatch(r"[a-z0-9.!#$%&'*+/=?^_`{|}~-]+", local)
            and all(re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", label)
                    for label in domain.split(".")))


def repair(args):
    source = source_aliases(args.legacy_db, args.legacy_schema)
    if not source["password_login"]:
        raise SystemExit("Legacy password login was not explicitly enabled")
    aliases = [row for row in source["aliases"] if is_mailbox(row["email_key"])]
    source_hex = json.dumps(aliases).encode().hex()
    script = "BEGIN; SET LOCAL lock_timeout = '2s'; SET LOCAL statement_timeout = '10s';\n"
    if args.apply_plan:
        script += """LOCK TABLE core_identity.user_profiles, core_identity.email_addresses
            IN SHARE ROW EXCLUSIVE MODE;
"""
    script += "CREATE TEMP TABLE legacy_email_input (payload text) ON COMMIT DROP;\n"
    script += f"COPY legacy_email_input FROM STDIN;\n{source_hex}\n\\.\n"
    script += TARGET_PLAN
    if args.apply_plan:
        script += TARGET_APPLY
    script += "SELECT to_jsonb(r) FROM email_login_receipt r;\n"
    script += "COMMIT;\n" if args.apply_plan else "ROLLBACK;\n"
    result = psql(args.core_db, script, identity_import=args.identity_import,
                  apply_plan=args.apply_plan or "")
    return {"status": "applied" if args.apply_plan else "preview", **result}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--legacy-db", required=True)
    parser.add_argument("--legacy-schema", required=True)
    parser.add_argument("--core-db", required=True)
    parser.add_argument("--identity-import", required=True, help="Core identity-only migration ID")
    parser.add_argument("--apply-plan", help="SHA-256 from the reviewed preview")
    args = parser.parse_args()
    for database in (args.legacy_db, args.core_db):
        if not re.fullmatch(r"[a-zA-Z0-9_-]+", database):
            parser.error("use a local database name")
    if args.apply_plan and not re.fullmatch(r"[0-9a-f]{64}", args.apply_plan):
        parser.error("--apply-plan must be the preview SHA-256")
    print(json.dumps(repair(args), sort_keys=True))


if __name__ == "__main__":
    main()
