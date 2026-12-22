"""One-shot catalog refresh. No production HTTP session, inference or wallet operations."""

import argparse
import fcntl
import json
import os
import subprocess
import sys
import time
import tomllib
import urllib.request
from pathlib import Path

from catalog import (
    ORIGIN,
    Hold,
    bootstrap,
    candidates,
    channel,
    choose,
    digest,
    ownership,
    proposal,
    quote,
    source_id,
    record_success,
    require,
)
from check_model_costs import table, compare
from preflight import preflight
import vendor_prices
import inventory
from release import execute, rollback_pair, snapshot, transaction, versions

HERE = Path(__file__).resolve().parent


def read(path):
    return json.loads(path.read_text())


def save(path, data):
    tmp = path.with_suffix(".tmp")
    with tmp.open("w") as f:
        json.dump(data, f, sort_keys=True, separators=(",", ":"))
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def fetch(request):
    # Only the unprivileged service user performs internet requests.
    proc = subprocess.run(
        [
            "/usr/bin/runuser",
            "-u",
            "lmm-core",
            "--",
            sys.executable,
            "-EBs",
            str(HERE / "provider.py"),
        ],
        text=True,
        input=json.dumps(request),
        capture_output=True,
        timeout=145,
    )
    require(proc.returncode == 0, "provider_unavailable")
    return json.loads(proc.stdout)


def ready(port):
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(f"http://127.0.0.1:{port}/health/model-ready", timeout=5) as resp:
        status = json.load(resp)
    require(
        status.get("service") == "lmm-core"
        and status.get("status") == "ready"
        and status.get("database") is True,
        "not_ready",
    )


def verify_runtime(site):
    pid = int(
        subprocess.check_output(
            ["/usr/bin/systemctl", "show", "--value", "-p", "MainPID", site["service"]]
        )
    )
    require(pid > 1 and Path(site["core"]).samefile(f"/proc/{pid}/exe"), "core_changed")
    ready(site["port"])
    return Path(site["core"]).resolve()


def schedule(raw, state, limit):
    ids = sorted({s for _, _, s, _ in raw})
    if len(ids) <= limit:
        return raw
    i = state["cursor"] % len(ids)
    selected = set((ids[i:] + ids[:i])[:limit])
    state["cursor"] = (i + limit) % len(ids)
    return [row for row in raw if row[2] in selected]


def openai_channel_tariff(mid, official, quote, multiplier):
    # OpenRouter's single creation rate cannot describe OpenAI's two TTLs.
    # Match the vendor ID exactly and still require channel-cost coverage.
    model = mid.removeprefix("openai/")
    spec = official["prices"].get(model)
    require(spec, "no_official_quote")
    price = vendor_prices.new_tariff(model, spec)
    sale = {
        **price,
        "group_multiplier_ppm": multiplier,
        "speed_multiplier_ppm": 1_000_000,
    }
    audit = compare(sale, quote, retained_ppm=900000, cost_ppm=1080000)
    require(audit["status"] == "covered_text_rates", "channel_above_vendor")
    return price


def observe_features(source, value, state, status):
    # Record upstream declarations even when billing rules prevent publication.
    # Never forward unknown tools or persist their bodies.
    summary = value["summary"]
    if summary.get("id") != source:
        return
    active = [e for e in value["endpoints"] if e.get("model_id") == source
              and e.get("status") == 0 and e.get("service_tier") in (None, "standard")]
    if not active:
        return

    def names(values):
        return sorted({v for v in values if isinstance(v, str) and v.isascii()
                       and v.isprintable() and 0 < len(v) <= 96})[:128]

    arch = summary["architecture"]
    features = {
        "input": names(arch["input_modalities"]),
        "output": names(arch["output_modalities"]),
        "parameters": names(summary["supported_parameters"]),
        "native_tools": names(k for e in active if isinstance(e.get("native_tools"), dict)
                              for k in e["native_tools"]),
    }
    known = state.setdefault("observed_features", {})
    previous = known.get(source, {})
    if previous != features:
        status.setdefault("feature_changes", {})[source] = {
            k: {"added": sorted(set(v) - set(previous.get(k, []))),
                "removed": sorted(set(previous.get(k, [])) - set(v))}
            for k, v in features.items() if previous.get(k) != v
        }
        known[source] = features


def observe_catalog(rows, state, status):
    if not rows:
        return
    prior = state.get("public_features", {})
    if len(rows) < len(prior) * 0.7:
        status["public_catalog"] = "incomplete"
        return
    status["public_catalog"] = len(rows)
    if prior:
        changes = {
            "new": sorted(rows.keys() - prior.keys()),
            "missing": sorted(prior.keys() - rows.keys()),
            "changed": {
                mid: {key: {"added": sorted(set(values) - set(prior[mid].get(key, []))),
                            "removed": sorted(set(prior[mid].get(key, [])) - set(values))}
                      for key, values in current.items() if values != prior[mid].get(key)}
                for mid, current in rows.items() if mid in prior and current != prior[mid]
            },
        }
        if any(changes.values()):
            status["public_changes"] = changes
            state["last_public_change"] = dict(observed_at=int(time.time()), **changes)
    state["public_features"] = rows


def discover(pair, cfg, model_file, limits, state, status):
    policies = cfg["channel"]
    changes = []
    official = None
    if cfg.get("sync_official_prices"):
        if "vendor" not in state:
            state["vendor"] = vendor_prices.tracked(pair)
        try:
            official = vendor_prices.download()
        except (Hold, subprocess.TimeoutExpired, ValueError):
            official = {"prices": {}, "unavailable": ["vendor_sources"]}
        changes = vendor_prices.changes(pair, state, cfg, official, status)
    upstreams = []
    for p in policies:
        if p["id"] in cfg.get("paused_channels", []):
            status["channels"][str(p["id"])] = "paused"
            continue
        try:
            u, _, _ = channel(pair, p)
            upstreams.append(u)
        except Hold as exc:
            status["channels"][str(p["id"])] = str(exc)
    try:
        replies = fetch({"model_file": model_file, "channels": upstreams}) if upstreams else {}
    except (Hold, subprocess.TimeoutExpired, ValueError):
        replies = {}
    observed = {}
    for u in upstreams:
        cid = u["id"]
        reply = replies.get(str(cid))
        prev = pair[1]["discoveries"][str(cid)]["models"]
        if not reply or len(reply["models"]) < max(1, len(prev) * 0.7):
            status["channels"][str(cid)] = "incomplete_or_failed"
            continue
        observed[cid] = reply
        status["channels"][str(cid)] = len(reply["models"])
    require(observed or (official and official["prices"]), "no_healthy_source")
    raw = candidates(pair, policies, state, observed)
    raw = [row for row in raw if row[1] not in cfg.get("exclude_models", [])]
    batch = schedule(raw, state, cfg["max_quotes"])
    status["backlog"] = len(raw) - len(batch)
    ids = sorted({source for _, _, source, _ in batch})
    try:
        quotes = fetch({"quotes": ids, "watch": True})
        observe_catalog(quotes.pop("_public", None), state, status)
        status["community_catalog_matches"] = quotes.pop("_community", None)
    except (Hold, subprocess.TimeoutExpired, ValueError):
        quotes = {}
    status["community_matches"] = sum(bool(v and v.get("community")) for v in quotes.values())
    status["checked_prices"] = len(ids)
    status["tracked_prices"] = len(state["owned"])
    for p, mid, source, refresh in batch:
        try:
            value = quotes.get(source)
            require(value, "quote_unavailable")
            try:
                observe_features(source, value, state, status)
            except (KeyError, TypeError, AttributeError):
                status.setdefault("invalid_feature_data", []).append(source)
            price, meta = quote(source, value["summary"], value["endpoints"], limits)
            if p["kind"] not in ("free", "paid"):
                meta["metadata"]["input_modalities"] = [
                    x for x in meta["metadata"]["input_modalities"] if x != "video"
                ]
            reference = value.get("community")
            if reference:
                differences = sorted(
                    k for k, v in reference.items() if v != meta["metadata"].get(k)
                )
                if differences:
                    status.setdefault("capability_drift", []).append([source, differences])
            direct = official is not None and p["kind"] in ("gpt", "claude")
            if direct:
                require(not refresh and mid in official["prices"], "no_official_quote")
                price = vendor_prices.new_tariff(mid, official["prices"][mid])
            has_ttl = False
            if official is not None and p["kind"] == "paid" and mid.startswith("openai/gpt-"):
                previous = pair[1]["official_prices"]["models"].get(mid, {}).get("tiered", {})
                reference = official["prices"].get(mid.removeprefix("openai/"))
                require(reference, "no_official_quote")
                has_ttl = previous.get("uses_cache_write_12h") or any(
                    "cache_write_12h" in meters for _, meters in reference["tiers"]
                )
                if has_ttl:
                    price = openai_channel_tariff(mid, official, price, p["multiplier_ppm"])
            item = choose(pair, state, p, mid, refresh, price, meta, table)
            if has_ttl and item:
                item["vendor_id"] = mid.removeprefix("openai/")
            if direct and item:
                item["direct"] = True
            if item:
                changes.append(item)
        except (ValueError, KeyError, TypeError, IndexError, ArithmeticError) as exc:
            reason = str(exc) if isinstance(exc, Hold) else "malformed_quote"
            status["held"].append([p["group"], mid, reason])
    # A class of model using a shared price must be compiled for all affected groups.
    changes.sort(key=lambda i: (i["refresh"], i["model"], i["policy"].get("id", 0)))
    selected = []
    for name in dict.fromkeys(i["model"] for i in changes):
        block = [i for i in changes if i["model"] == name]
        if any(i["refresh"] for i in block):
            current = {r["group"] for r in pair[0]["pricing"]["rules"] if r["model"] == name}
            if any(i["policy"]["kind"] == "vendor" for i in block):
                current = {r["group"] for r in pair[0]["routing"]["routes"] if r["model"] == name}
            groups = {i["policy"]["group"] for i in block if i["refresh"]}
            if current != groups or len(groups) != len(block):
                status["held"].append(["shared", name, "partial_quote"])
                continue
        if len(selected) + len(block) <= cfg["max_changes"]:
            selected.extend(block)
        else:
            status["backlog"] += len(block)
    return observed, selected


def adopt(pair, cfg, limits, state):
    # Only adopt previously imported single-route feed prices that still agree
    # exactly with today's quote. Leave native tariffs and operator edits alone.
    d, b = pair
    feed = {}
    for p in cfg["channel"]:
        for r in d["routing"]["routes"]:
            m = r["model"]
            if not (
                p["kind"] in ("paid", "free")
                and r["enabled"]
                and r["group"] == p["group"]
                and source_id(p["kind"], m) == m
                and len(r["targets"]) == 1
                and r["targets"][0]["upstream_id"] == p["id"]
                and r["targets"][0]["enabled"]
                and r["targets"][0]["upstream_model"] == m
                and m not in b["discoveries"][str(p["id"])].get("pending_models", [])
                and m not in cfg.get("exclude_models", [])
                and p["id"] not in cfg.get("paused_channels", [])
            ):
                continue
            price = b["official_prices"]["models"].get(m, {})
            rules = [x for x in d["pricing"]["rules"] if x["model"] == m]
            if (
                price.get("billing_mode") == "tokens"
                and price.get("source") == ORIGIN + "/models/" + m + "/endpoints"
                and len(rules) == 1
                and rules[0]["group"] == p["group"]
                and rules[0]["group_multiplier_ppm"] == p["multiplier_ppm"]
                and any(
                    c["upstream_id"] == p["id"]
                    and c["upstream_model"] == m
                    and c["contract_revision"].startswith("catalog-")
                    for c in b["contexts"]
                )
            ):
                feed[m] = price
    require(len(feed) <= cfg["max_quotes"], "initial_import_too_large")
    prices = fetch({"quotes": sorted(feed)}) if feed else {}
    for m, old in feed.items():
        try:
            v = prices[m]
            price, _ = quote(m, v["summary"], v["endpoints"], limits)
            if table(price) == table(old):
                state["owned"][m] = ownership(pair, m)
        except (ValueError, KeyError, TypeError, IndexError, ArithmeticError):
            continue


def publish(site, expected, candidate):
    database = site["database"]
    execute(database, transaction(expected, candidate, commit=True))
    require(snapshot(database)["pair"] == candidate, "post_commit_version_changed")
    time.sleep(3)
    ready(site["port"])


def reconcile(args, site, cfg, base, status):
    database = site["database"]
    core = verify_runtime(site)
    model_file = tomllib.loads(Path(site["core_config"]).read_text())["model"]["config_file"]
    limits = tomllib.loads(Path(model_file).read_text())
    current = snapshot(database)
    pair = current["pair"]
    status.update(version=versions(pair), digest=current["digest"])
    sf = base / "state.json"
    if args.initialize:
        require(not sf.exists(), "already_initialized")
        for p in cfg["channel"]:
            channel(pair, p)
        state = bootstrap(pair, cfg["channel"])
        if cfg.get("adopt_matching_feed_prices"):
            adopt(pair, cfg, limits, state)
        status["tracked_prices"] = len(state["owned"])
        state["policy"] = digest(cfg["channel"])
        save(sf, state)
        status.update(result="initialized")
        return
    if args.rollback is not None:
        require(args.rollback == versions(pair)[0], "rollback_version_changed")
        record = read(base / f"release-{args.rollback}.json")
        require(current["digest"] == record["after_digest"], "rollback_digest_changed")
        target = rollback_pair(record["before"])
        publish(site, pair, target)
        status.update(
            result="reverted",
            version=versions(target),
            digest=snapshot(database)["digest"],
        )
        return
    state = read(sf)
    require(
        state["format"] == 1 and state["policy"] == digest(cfg["channel"]),
        "policy_changed",
    )
    intent = base / "intent.json"
    if intent.exists():
        pending = read(intent)
        if current["digest"] == pending["after_digest"]:
            state = pending["state"]
        elif current["digest"] != pending["before_digest"]:
            # A newer manual release takes precedence. Mark these IDs as already seen.
            for key, ids in pending["state"]["ignored"].items():
                state["ignored"][key] = sorted(set(state["ignored"][key]) | set(ids))
            state["owned"] = {}
        if args.apply:
            save(sf, state)
            intent.unlink()
    obs, items = discover(pair, cfg, model_file, limits, state, status)
    if cfg.get("sync_inventory_prices") and not pair[1].get("price_drafts") and not items:
        # Refresh prices for previously discovered, unrouted SKUs separately.
        # A reference must never activate a route or change any billable rule.
        quotes = inventory.download()
        feed = vendor_prices.download()["prices"]
        planned, refs = inventory.catalog(pair, cfg, state, feed, quotes, status)
        if args.apply:
            save(base / "reference.json", dict(observed_at=int(time.time()), prices=refs))
        items = planned[:256]
        status["backlog"] += len(planned) - len(items)
    if args.apply:
        save(sf, state)
    if not items:
        status.update(result="unchanged")
        return
    now = int(time.time())
    request = proposal(pair, items, obs, now)
    result, proof = preflight(str(core), model_file, pair, request, items)
    status.update(
        preview=proof,
        changes=[
            [i["policy"]["group"], i["model"],
             ("capabilities" if i["price"] == pair[1]["official_prices"]["models"].get(i["model"])
              else "price+capabilities") if i.get("capabilities") else "price" if i["refresh"] else "new"]
            for i in items
        ],
    )
    if not args.apply:
        status.update(result="preview")
        return
    if any(i.get("reference") for i in items):
        fresh = inventory.download()
        vendors = vendor_prices.download()["prices"]
        for item in items:
            mid = item["model"]
            require(
                item.get("reference")
                and (
                    inventory.claude(mid, vendors)
                    if mid.startswith("claude-")
                    else inventory.router(mid, fresh[mid], cfg.get("allow_auto_code_cost"))
                )
                == item["price"],
                "reference_changed",
            )
    # Confirm a second live reading before committing any first-party change.
    selected = [
        i for i in items if i["policy"]["kind"] == "vendor" or i.get("direct") or i.get("vendor_id")
    ]
    if selected:
        confirmation = vendor_prices.download()
        book = pair[1]["official_prices"]["models"]
        for item in selected:
            mid = item["model"]
            vendor_id = item.get("vendor_id", mid)
            spec = confirmation["prices"].get(vendor_id)
            require(spec, "unconfirmed_source")
            if item.get("direct") or item.get("vendor_id"):
                recognized = vendor_prices.new_tariff(vendor_id, spec)
                require(table(recognized) == table(item["price"]), "unconfirmed_new_price")
            else:
                prior_price = book.get(mid) or next(
                    r
                    for r in pair[0]["pricing"]["rules"]
                    if r["model"] == mid and r["group"] == item["policy"]["group"]
                )
                require(
                    vendor_prices.mapped(mid, prior_price, spec) == item["price"],
                    "unconfirmed_price",
                )
    require(
        core == verify_runtime(site) and time.time() - status["started"] < 600,
        "stale_preview",
    )
    after = result["pair"]
    number = versions(after)[0]
    record_success(state, pair, after, items)
    for item in items:
        if item.get("direct") or item["policy"]["kind"] == "vendor":
            mid = item["model"]
            state["vendor"][mid] = vendor_prices.fingerprint(after, mid)
            state["owned"].pop(mid, None)
    save(
        base / f"release-{number}.json",
        dict(
            before=pair,
            after_digest=result["digest"],
            approval=proof,
            changes=status["changes"],
        ),
    )
    save(
        intent,
        dict(before_digest=current["digest"], after_digest=result["digest"], state=state),
    )
    publish(site, pair, after)
    save(sf, state)
    intent.unlink()
    status.update(result="published", version=versions(after), digest=result["digest"])
    for old in sorted(base.glob("release-*.json"), key=lambda f: f.stat().st_mtime)[:-12]:
        old.unlink()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", type=Path, required=True)
    parser.add_argument("--policy", type=Path, required=True)
    mode = parser.add_mutually_exclusive_group(required=True)
    for name in ("initialize", "check", "apply"):
        mode.add_argument("--" + name, action="store_true")
    mode.add_argument("--rollback", type=int, metavar="CURRENT_ROUTING_VERSION")
    args = parser.parse_args()
    os.umask(0o077)
    site = tomllib.loads(args.site.read_text())
    cfg = tomllib.loads(args.policy.read_text())
    require(1 <= cfg["max_quotes"] <= 48 and 1 <= cfg["max_changes"] <= 32, "invalid_limits")
    require(
        len(cfg["channel"]) == len({p["id"] for p in cfg["channel"]}),
        "duplicate_channel",
    )
    base = Path(site["state"])
    base.mkdir(mode=0o700, parents=True, exist_ok=True)
    require(base.stat().st_uid == 0 and base.stat().st_mode & 0o077 == 0, "insecure_state")
    status = dict(started=int(time.time()), channels={}, held=[], changes=[])
    with (base / "sync.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        try:
            reconcile(args, site, cfg, base, status)
        except Exception as exc:
            # HTTP bodies, SQL, configuration values and credentials never enter the journal.
            status.update(
                result="failed",
                reason=str(exc) if isinstance(exc, Hold) else type(exc).__name__,
            )
        status["finished"] = int(time.time())
        if not args.check:
            save(base / "last.json", status)
        print(json.dumps(status, separators=(",", ":"), ensure_ascii=False))
        return 1 if status["result"] == "failed" else 0


if __name__ == "__main__":
    sys.exit(main())
