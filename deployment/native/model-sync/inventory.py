"""Populate unrouted inventory without changing any live price or routing selector."""

from copy import deepcopy
from fractions import Fraction
import json
import re
import subprocess
import sys
from pathlib import Path

from catalog import ORIGIN, Hold, amount, digest, require
from vendor_prices import BASE, new_tariff

ARCHIVE = "https://www-cdn.anthropic.com/files/4zrzovbb/website/3684c2faafb97418665782cea0001f439f74b1d2.pdf#page=3"
# Exact SKU spellings only. Never map an arbitrary date or a later family.
OLD = {
    "claude-3-5-haiku-20241022": ("0.8", "4", "1", "1.6", "0.08"),
    "claude-3-5-sonnet-20240620": ("3", "15", "3.75", "6", "0.3"),
    "claude-3-5-sonnet-20241022": ("3", "15", "3.75", "6", "0.3"),
    "claude-3-7-sonnet-20250219": ("3", "15", "3.75", "6", "0.3"),
}
NAMES = {
    "claude-opus-4-1-20250805": "claude-opus-4-1",
    "claude-opus-4-20250514": "claude-opus-4",
    "claude-sonnet-4-20250514": "claude-sonnet-4",
    **{
        f"claude-{v}": "claude-" + v.replace(".", "-")
        for v in (
            "haiku-4.5",
            "haiku-5.5",
            "opus-4.5",
            "opus-4.6",
            "opus-4.7",
            "opus-4.8",
            "sonnet-4.5",
            "sonnet-4.6",
            "sonnet-5.5",
        )
    },
}
DYNAMIC = {
    "openrouter/fusion",
    "nvidia/switchyard",
    "openrouter/auto-beta",
    "typesafe/jev-router",
}
METERS = {
    "input": "prompt",
    "output": "completion",
    "cache_read": "input_cache_read",
    "cache_write": "input_cache_write",
    "cache_write_1h": "input_cache_write_1h",
}
EXTRAS = {
    "image",
    "audio",
    "image_output",
    "audio_output",
    "input_audio_cache",
    "internal_reasoning",
    "web_search",
    "request",
}


def download():
    p = subprocess.run(
        [
            "/usr/bin/runuser",
            "-u",
            "nobody",
            "--",
            sys.executable,
            "-EBs",
            str(Path(__file__).with_name("provider.py")),
        ],
        input='{"inventory":true}',
        text=True,
        capture_output=True,
        timeout=30,
    )
    require(p.returncode == 0 and len(p.stdout) <= 8388608, "inventory_unavailable")
    return index(json.loads(p.stdout))


def index(rows):
    require(isinstance(rows, list) and 0 < len(rows) <= 10000, "inventory_shape")
    quotes = {r["id"]: r for r in rows}
    require(len(rows) == len(quotes), "duplicate_inventory_id")
    return quotes


def claude(mid, official):
    if mid in OLD:
        values = dict(
            zip(
                ("input", "output", "cache_write", "cache_write_1h", "cache_read"),
                (int(Fraction(n) * 10**6) for n in OLD[mid]),
            )
        )
        price = new_tariff(mid, dict(vendor="anthropic", tiers=[[None, values]]))
        return dict(
            price,
            source=ARCHIVE,
            source_unit="USD/1M tokens · archived standard, up to 200K",
        )
    spec = official.get(NAMES.get(mid, mid))
    require(spec and spec["vendor"] == "anthropic", "unknown_anthropic_id")
    return new_tariff(mid, spec)


def coefficient(raw):
    exact = amount(raw) * 1_000_000
    require(
        exact <= 1000 and exact.denominator <= 10**18 and exact.numerator < 2**64, "rate_bounds"
    )
    return dict(numerator=exact.numerator, denominator=exact.denominator)


def router(mid, record, allow_auto_code=False):
    require(record["id"] == mid, "wrong_identifier")
    p = record["pricing"]
    url = ORIGIN + "/models"
    if p["prompt"] == p["completion"] == "-1":
        require(
            mid in DYNAMIC or (allow_auto_code is True and mid == "openrouter/auto-code"),
            "metered_router_requires_core_support",
        )
        return dict(
            billing_mode="upstream_cost",
            rates=BASE.copy(),
            source=url,
            source_unit="USD · actual routed cost",
        )
    if mid == "google/lyria-4" and amount(p["prompt"]) == amount(p["completion"]) == 0:
        fee = amount(p["request"]) * 10**6
        require(fee.denominator == 1 and fee > 0, "request_price")
        return dict(
            billing_mode="tokens",
            rates=dict(BASE, request=int(fee)),
            source=url,
            source_unit="micro-USD/successful request",
        )
    values = {k: v for k, v in p.items() if k != "overrides"}
    require(set(values) <= set(METERS.values()) | EXTRAS, "unknown_fee")
    require(not amount(values.get("request", 0)), "mixed_request")
    for value in values.values():
        amount(value)
    overrides = p.get("overrides", [])
    require(isinstance(overrides, list) and len(overrides) <= 64, "invalid_bands")
    schedule = any("utc_days" in row or "utc_start" in row for row in overrides)
    rows = {0: values}
    for alt in overrides:
        if schedule:
            require(
                set(alt) <= set(values) | {"utc_days", "utc_start", "utc_end"},
                "mixed_schedule",
            )
            for key in set(alt) & set(values):
                if amount(alt[key]) > amount(values[key]):
                    values[key] = alt[key]
        else:
            cap = alt["min_prompt_tokens"]
            require(
                type(cap) is int
                and 0 < cap <= 100_000_000
                and cap not in rows
                and set(alt) <= set(values) | {"min_prompt_tokens"},
                "invalid_context_band",
            )
            rows[cap] = {**values, **alt}
    require(len(rows) <= 12, "too_many_tiers")
    ordered = sorted(rows)
    tiers = []
    for start, end in zip(ordered, ordered[1:] + [None]):
        row = rows[start]
        free = mid.endswith(":free")
        if free:
            require(
                not any(amount(v) for k, v in row.items() if k != "min_prompt_tokens"),
                "nonzero_free",
            )
        else:
            require(
                amount(row["prompt"]) > 0
                and (
                    amount(row["completion"]) > 0
                    or mid in {"scaledown/summarize", "scaledown/extract"}
                ),
                "zero_paid",
            )
        rates = {
            k: coefficient(row.get(v, 0))
            for k, v in METERS.items()
            if k != "cache_write_1h" or v in values
        }
        tiers.append(dict(up_to_input_tokens=end, rates=rates))
    writes = "input_cache_write" in values
    data = dict(
        revision=2 if writes else 1,
        tiers=tiers,
        uses_cache_read="input_cache_read" in values,
        uses_cache_write=writes,
        source_digest=digest([mid, p]),
    )
    if "input_cache_write_1h" in values:
        require(writes, "missing_generic_write")
        data["uses_cache_write_1h"] = True
    unit = "USD/1M text tokens · reference"
    if schedule:
        unit += " · calendar maximum"
    for k in ("image_output", "audio_output", "audio"):
        if k in p and amount(p[k]):
            unit += f" · {k} {amount(p[k]) * 10**6}/1M"
    if "video" in record["architecture"]["output_modalities"]:
        unit += " · video not quoted"
    require(len(unit.encode()) <= 128, "long_unit")
    return dict(
        billing_mode="tiered_decimal",
        rates=BASE.copy(),
        tiered=data,
        source=url,
        source_unit=unit,
    )


def catalog(pair, cfg, state, sources, prices, status):
    d, b = pair
    book = b["official_prices"]
    policies = {
        str(p["id"]): p for p in cfg["channel"] if p["id"] not in cfg.get("paused_channels", [])
    }
    occupied = {r["model"] for r in d["routing"]["routes"]} | {
        r["model"] for r in d["pricing"]["rules"]
    }
    reserved = occupied | set(book.get("follows", {})) | set(book.get("follows", {}).values())
    groups = {}
    for cid, p in policies.items():
        if p["kind"] not in ("paid", "free", "claude"):
            continue
        for m in b["discoveries"].get(cid, {}).get("models", []):
            if p["kind"] == "claude":
                if not m.startswith("claude-"):
                    continue
            elif m.endswith(":free") != (p["kind"] == "free"):
                continue
            groups[m] = p["group"]
    planned = []
    refs = {}
    owned = state.get("inventory", {})
    for m, g in sorted(groups.items()):
        if m in reserved or m in cfg.get("exclude_models", []):
            continue
        previous = book["models"].get(m)
        if previous and owned.get(m) != digest(previous):
            continue
        try:
            require(
                re.fullmatch(r"[A-Za-z0-9_.~/:@-]{1,200}", m)
                and not m.endswith(("/fast", "/ultrafast")),
                "invalid_id",
            )
            if m.startswith("claude-"):
                price = claude(m, sources)
            else:
                require(m in prices, "no_exact_listing")
                refs[m] = deepcopy(prices[m]["pricing"])
                price = router(m, prices[m], cfg.get("allow_auto_code_cost"))
            if price != previous:
                planned.append(
                    dict(
                        model=m,
                        price=price,
                        refresh=True,
                        managed=False,
                        reference=True,
                        policy=dict(kind="reference", group=g),
                    )
                )
        except (ValueError, TypeError, IndexError, KeyError, ArithmeticError) as exc:
            status["held"].append(
                [
                    "reference",
                    m,
                    str(exc) if isinstance(exc, Hold) else "malformed_quote",
                ]
            )
    status["reference_candidates"] = len(planned)
    return planned, refs
