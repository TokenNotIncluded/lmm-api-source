#!/usr/bin/env python3
"""Measure Core94 targets only in a GitHub-hosted, disposable PostgreSQL fixture.

This does not deploy or upgrade any database. SQLx creates one isolated database
per measurement. Only the three explicit target JSON files may be changed.
"""
from __future__ import annotations
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
CORE = ROOT / "services/core"
TARGET = CORE / "src/core_schema/upgrade"
ALLOWLIST = (
    "services/core/src/core_schema/upgrade/fresh70_target.json",
    "services/core/src/core_schema/upgrade/git_store_sales_credit_target.json",
    "services/core/src/core_schema/upgrade/git_store_sales_credit_optional_targets.json",
)
PREDECESSORS = {
    "base": "9fd87356a436b42b0c04840d2be468c1d4b6db3a176bc0ce65c432b9b91f97e7",
    "billing": "33ea280a0eb5153d0f32a076465854977f9deef5d4c8c0669e1e58fbefcc19bc",
    "profile": "1f9f13ecf3e68fc3a73b55f8265c056552bafb303b0b5df9e1f4fe66471f8637",
    "billing_store": "87e864e8b6e6696ff0f39966ca723c785c3f2cc0be287dace28d034f545f6f1c",
    "profile_store": "4de1c4373f9c54e1d0d8d86c37e40a537b89892877c2057903665d184337df91",
}
PRE_MANIFEST = "6b28c1ef48fb1feb359f297ac2c0bc3573cd56627c5579e55a1175fb4331d84d"

def digest(value: bytes) -> str:
    return hashlib.sha256(value).hexdigest()

def run(cargo: list[str], *args: str, capture: bool = False) -> bytes:
    result = subprocess.run(cargo + list(args), cwd=CORE, check=True,
                            stdout=subprocess.PIPE if capture else None)
    return result.stdout or b""

def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True,
                        help="new artifact directory; must not already exist")
    parser.add_argument("--toolchain", default="1.100.0")
    parser.add_argument("--verify", action="store_true",
                        help="run Core finance, fresh-schema and manifest acceptance after capture")
    args = parser.parse_args()
    if os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("target capture requires the dedicated GitHub-hosted job")
    connection = urlsplit(os.environ.get("DATABASE_URL", ""))
    if connection.scheme not in ("postgres", "postgresql") or connection.hostname not in ("127.0.0.1", "localhost"):
        raise SystemExit("capture requires its loopback disposable PostgreSQL service")
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", args.toolchain):
        raise SystemExit("explicit Rust toolchain version required")
    output = args.output.resolve()
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    cargo = ["cargo", f"+{args.toolchain}"]
    # This command performs no configuration or database I/O, even while pins
    # are intentionally pending. Preserve its exact bytes as review evidence.
    manifest_bytes = run(cargo, "run", "--locked", "--bin", "lmm-core", "--", "schema-manifest", capture=True)
    manifest = json.loads(manifest_bytes)
    canonical = json.dumps(manifest, ensure_ascii=False, separators=(",", ":")).encode() + b"\n"
    if canonical != manifest_bytes or len(manifest["components"]) != 94 or manifest["components"][93]["name"] != "git-store-sales-credit":
        raise SystemExit("unexpected compiled schema manifest")
    prefix = dict(manifest)
    prefix["components"] = prefix["components"][:93]
    prefix_bytes = json.dumps(prefix, ensure_ascii=False, separators=(",", ":")).encode() + b"\n"
    if digest(prefix_bytes) != PRE_MANIFEST:
        raise SystemExit("published Core93 component bytes changed")
    manifest_hash = digest(manifest_bytes)
    (output / "schema-manifest.json").write_bytes(manifest_bytes)
    os.environ["LMM_GIT_STORE_SALES_CREDIT_CAPTURE_DIR"] = str(output)
    run(cargo, "test", "--locked", "--lib", "core_schema::upgrade::git_store_sales_credit::capture::",
        "--", "--ignored", "--nocapture", "--test-threads=1")
    records = {}
    for name, predecessor in PREDECESSORS.items():
        record = json.loads((output / f"{name}.json").read_text())
        if (record["fixture"] != name or record["component_count"] != 94
                or record["manifest_sha256"] != manifest_hash
                or record["predecessor_manifest_sha256"] != PRE_MANIFEST
                or record["predecessor_catalog_sha256"] != predecessor
                or record["catalog_query_sha256"] != manifest["catalog"]["query_sha256"]
                or not 180000 <= record["server_version_num"] < 190000
                or record["preserved_existing_data"] is not True
                or not re.fullmatch(r"[a-f0-9]{64}", record["catalog_sha256"])):
            raise SystemExit(f"invalid captured evidence: {name}")
        expected_optional = []
        if name != "base": expected_optional.append("ssmcp_relay_billing.sql")
        if name in ("profile", "profile_store"): expected_optional.append("ssmcp_relay_oidc_profile.sql")
        if name in ("billing_store", "profile_store"): expected_optional.append("ssmcp_relay_store.sql")
        expected_hashes = {name: digest((CORE / "schema" / name).read_bytes()) for name in expected_optional}
        if record["optional_sql_sha256"] != expected_hashes:
            raise SystemExit("optional SQL differs from compiled capture")
        records[name] = record
    if len({entry["catalog_sha256"] for entry in records.values()}) != 5:
        raise SystemExit("captured variants unexpectedly collapsed")
    proposals = {
        ALLOWLIST[0]: {"catalog_sha256": records["base"]["catalog_sha256"],
                       "component_count": 94, "manifest_sha256": manifest_hash},
        ALLOWLIST[1]: {"manifest_sha256": manifest_hash,
                       "catalog_sha256": records["base"]["catalog_sha256"]},
        ALLOWLIST[2]: [{"predecessor_catalog_sha256": PREDECESSORS[name],
                       "catalog_sha256": records[name]["catalog_sha256"]}
                      for name in PREDECESSORS if name != "base"],
    }
    for path, proposal in proposals.items():
        (ROOT / path).write_text(json.dumps(proposal, indent=2) + "\n")
    # Target proposals are source-bound by their compiled manifest. No SQL,
    # old migration, grants, receipt or code is edited by this script.
    (output / "target-file-allowlist.json").write_text(json.dumps(ALLOWLIST, indent=2) + "\n")
    with (output / "core-git-store-sales-credit-targets.patch").open("wb") as patch:
        subprocess.run(["git", "diff", "--", *ALLOWLIST], cwd=ROOT, check=True, stdout=patch)
    if args.verify:
        run(cargo, "test", "--locked", "--lib", "commerce::git_store::")
        run(cargo, "test", "--locked", "--lib", "core_schema::upgrade::git_store_sales_credit::tests::")
        run(cargo, "test", "--locked", "--lib", "core_schema::upgrade::git_store::tests::")
        run(cargo, "test", "--locked", "--lib", "core_schema::upgrade::registry::tests::")
        run(cargo, "test", "--locked", "--test", "git_store", "--test", "fresh_schema", "--test", "schema_manifest_cli",
            "--test", "git_store_upgrade", "--test", "route_affinity_capacity_upgrade")
        run(cargo, "test", "--locked", "--lib", "ssmcp_relay::tests::")
        run(cargo, "test", "--locked", "--test", "commerce")
        run(cargo, "test", "--locked", "--test", "payments", "sales_credit::")
        run(cargo, "test", "--locked", "--test", "financial_profile", "--test", "wallet_projection",
            "--test", "admin_profile_independent")
    print(json.dumps({"component_count":94,"manifest_sha256":manifest_hash,
                      "catalog_sha256":records["base"]["catalog_sha256"],
                      "optional_variants":4,"verified":args.verify,"target_files":ALLOWLIST}))

if __name__ == "__main__":
    main()
