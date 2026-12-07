#!/usr/bin/env python3
"""Measure Core93 targets only in a GitHub-hosted, disposable PostgreSQL fixture.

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
    "services/core/src/core_schema/upgrade/git_store_target.json",
    "services/core/src/core_schema/upgrade/git_store_optional_targets.json",
)
PREDECESSORS = {
    "base": "e81f7782d46c47ea759d53fbc9aa9035ed4bbcd059451a1916b04adfe98c4162",
    "billing": "66aee14647300d30230620647940bf795b9b3fcbfb9f988e2ca1895da310ed80",
    "profile": "2dbc57089d030ea464301d49867c02b19f174b0c87540fc180284da9c4d25c69",
    "billing_store": "442deeb19e8bdd2086fdbf1e513aae7bcc7ecbce4cd9ce142310d055bede8f01",
    "profile_store": "b3cb9b57f2adb549db8bb3fe1eb16284630cd7d231379ad256f275edafa4709b",
}
PRE_MANIFEST = "9c810c638b6a43cd03b439d5e93b2f4406723c7c41c5b0d734a3b8b410ea774c"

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
    if canonical != manifest_bytes or len(manifest["components"]) != 93 or manifest["components"][92]["name"] != "git-store":
        raise SystemExit("unexpected compiled schema manifest")
    prefix = dict(manifest)
    prefix["components"] = prefix["components"][:92]
    prefix_bytes = json.dumps(prefix, ensure_ascii=False, separators=(",", ":")).encode() + b"\n"
    if digest(prefix_bytes) != PRE_MANIFEST:
        raise SystemExit("published Core92 component bytes changed")
    manifest_hash = digest(manifest_bytes)
    (output / "schema-manifest.json").write_bytes(manifest_bytes)
    os.environ["LMM_GIT_STORE_CAPTURE_DIR"] = str(output)
    run(cargo, "test", "--locked", "--lib", "core_schema::upgrade::git_store::capture::",
        "--", "--ignored", "--nocapture", "--test-threads=1")
    records = {}
    for name, predecessor in PREDECESSORS.items():
        record = json.loads((output / f"{name}.json").read_text())
        if (record["fixture"] != name or record["component_count"] != 93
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
                       "component_count": 93, "manifest_sha256": manifest_hash},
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
    with (output / "core-git-store-targets.patch").open("wb") as patch:
        subprocess.run(["git", "diff", "--", *ALLOWLIST], cwd=ROOT, check=True, stdout=patch)
    if args.verify:
        run(cargo, "test", "--locked", "--lib", "commerce::git_store::")
        run(cargo, "test", "--locked", "--lib", "core_schema::upgrade::git_store::tests::")
        run(cargo, "test", "--locked", "--lib", "core_schema::upgrade::registry::tests::")
        run(cargo, "test", "--locked", "--test", "git_store", "--test", "fresh_schema", "--test", "schema_manifest_cli",
            "--test", "git_store_upgrade", "--test", "route_affinity_capacity_upgrade")
        run(cargo, "test", "--locked", "--lib", "ssmcp_relay::tests::")
        run(cargo, "test", "--locked", "--test", "commerce")
    print(json.dumps({"component_count":93,"manifest_sha256":manifest_hash,
                      "catalog_sha256":records["base"]["catalog_sha256"],
                      "optional_variants":4,"verified":args.verify,"target_files":ALLOWLIST}))

if __name__ == "__main__":
    main()
