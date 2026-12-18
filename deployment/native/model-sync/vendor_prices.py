"""Translate verified USD prices into the existing Core tariff for every bound group."""

from copy import deepcopy
from decimal import Decimal
from fractions import Fraction
import hashlib
import json
from pathlib import Path
import subprocess
import sys

from catalog import Hold, digest, require
from vendor_sources import URLS, GPT, CLAUDE

BASE = {"input": 0, "output": 0, "cache_read": 0, "cache_write": 0, "request": 0}
# State Council notice 国办发明电〔2026〕10号, Nov 5, 2026.
# https://www.gov.cn/zhengce/zhengceku/202611/content_7085102.htm
HOLIDAYS_2027 = [
    (101, 103),
    (205, 213),
    (403, 405),
    (501, 505),
    (609, 609),
    (915, 915),
    (1001, 1007),
]
FAMILIES = {
    "gpt": "openai",
    "claude": "anthropic",
    "gemini": "google",
    "grok": "grok",
    "deepseek": "deepseek",
    "kimi": "kimi",
    "minimax": "minimax",
    "glm": "zai",
    "qwen3.8": "qwen",
}


def download():
    proc = subprocess.run(
        [
            "/usr/bin/runuser",
            "-u",
            "nobody",
            "--",
            sys.executable,
            "-EBs",
            str(Path(__file__).with_name("vendor_sources.py")),
        ],
        text=True,
        capture_output=True,
        timeout=70,
    )
    require(proc.returncode == 0 and len(proc.stdout) < 1_000_000, "official_fetch_failed")
    return json.loads(proc.stdout)


def exact(rate):
    require(type(rate) is int and 0 < rate <= 1_000_000_000, "invalid_amount")
    v = Fraction(rate, 1_000_000)
    return dict(numerator=v.numerator, denominator=v.denominator)


def usd(rate):
    v = Decimal(rate) / Decimal(1_000_000)
    return format(v, "f")


def calendar_update(cal, spec):
    require(
        cal["weekdays"] == [1, 2, 3, 4, 5]
        and cal["hour_ranges"] == [{"start": 1, "end": 4}, {"start": 6, "end": 10}]
        and cal["weekday_timezone"] == cal["hour_timezone"] == "UTC"
        and cal["excluded_date_timezone"] == "Asia/Shanghai",
        "calendar_mismatch",
    )
    existing = cal["excluded_dates"]
    holiday = [{"start": 20270000 + s, "end": 20270000 + e} for s, e in HOLIDAYS_2027]
    if not any(r["start"] >= 20270101 for r in existing):
        existing.extend(holiday)
    require(
        [v for v in existing if v["start"] // 10000 == 2027] == holiday and len(existing) <= 16,
        "calendar_dates",
    )
    dates = " || ".join(
        '(date("Asia/Shanghai") >= %d && date("Asia/Shanghai") <= %d)' % (r["start"], r["end"])
        for r in existing
    )

    def branch(name, m):
        return f'tier("{name}", p * {usd(m["input"])} + cr * {usd(m["cache_read"])} + c * {usd(m["output"])})'

    expression = (
        '(weekday("UTC") >= 1 && weekday("UTC") <= 5 && ((hour("UTC") >= 1 && hour("UTC") < 4)'
        ' || (hour("UTC") >= 6 && hour("UTC") < 10)) && !('
        + dates
        + ") ? "
        + branch("peak", spec["peak"])
        + " : "
        + branch("off_peak", spec["tiers"][0][1])
        + ") * (1)"
    )
    cal["source_expression"] = expression
    return hashlib.sha256(expression.encode()).hexdigest()


def price_source(spec, tiered):
    return dict(
        rates=BASE.copy(),
        billing_mode="tiered_decimal",
        source=URLS[spec["vendor"]],
        source_unit="USD/1M tokens",
        tiered=tiered,
    )


def new_tariff(mid, spec):
    # Never use a reseller's generic cache write for a direct API with two TTLs.
    vendor = spec["vendor"]
    require(
        FAMILIES[mid.split("-")[0]] == vendor and vendor in ("openai", "anthropic"),
        "source_mismatch",
    )
    openai = vendor == "openai"
    meter = GPT if openai else CLAUDE
    tiers = []
    for cap, prices in spec["tiers"]:
        require(set(prices) == set(meter), "missing_cache_write_tier")
        tiers.append(dict(up_to_input_tokens=cap, rates={k: exact(v) for k, v in prices.items()}))
    data = dict(
        revision=4 if openai else 2,
        uses_cache_read=True,
        uses_cache_write=True,
        tiers=tiers,
        source_digest=digest([mid, spec]),
    )
    data["uses_cache_write_12h" if openai else "uses_cache_write_1h"] = True
    return price_source(spec, data)


def update_row(mid, old, values, spec, uses_writes):
    rated = old["rates"]
    require({"input", "output", "cache_read"} <= values.keys(), "incomplete")
    require(set(values) <= set(GPT) | set(CLAUDE), "unknown_meter")
    if uses_writes:
        for name in ("cache_write", "cache_write_1h", "cache_write_12h"):
            if name in rated and rated[name]["numerator"]:
                require(name in values, "missing_write_meter")
    for meter, amount in values.items():
        if not uses_writes and meter.startswith("cache_write"):
            # The legacy K3 adapter has no cache-creation counter. Keep its
            # input semantics. Updating a price must not change the usage protocol.
            require(mid == "kimi-k3" or not amount, "unsupported_write")
            continue
        require(meter in rated, "new_meter")
        previous = Fraction(rated[meter]["numerator"], rated[meter]["denominator"])
        val = exact(amount)
        current = Fraction(val["numerator"], val["denominator"])
        if previous == current:
            continue
        # The published Gemini 3.5 -> 3.6 alias changed the output rate by >50%.
        migrated = (
            mid == "gemini-3.5-flash"
            and spec.get("billed_as") == "gemini-3.6-flash"
            and meter == "output"
            and previous == 9
            and current == Fraction(15, 4)
        )
        require(migrated or previous / 2 <= current <= previous * 2, "large_price_change")
        rated[meter] = val


def mapped(mid, current, spec):
    original = current["tiered"]
    out = deepcopy(original)
    require(FAMILIES[mid.split("-")[0]] == spec["vendor"], "wrong_vendor")
    require(len(out["tiers"]) == len(spec["tiers"]) and out["uses_cache_read"], "tier_shape")
    require(("calendar" in out) == ("peak" in spec), "missing_schedule")
    for old, (cap, values) in zip(out["tiers"], spec["tiers"]):
        if old["up_to_input_tokens"] != cap:
            require(
                spec["vendor"] == "grok" and (old["up_to_input_tokens"], cap) == (200000, 199999),
                "threshold_change",
            )
            old["up_to_input_tokens"] = cap
        update_row(mid, old, values, spec, out["uses_cache_write"])
    if "peak" in spec:
        cal = out["calendar"]
        require(len(cal["match_tiers"]) == 1, "calendar_tiers")
        update_row(mid, cal["match_tiers"][0], spec["peak"], spec, out["uses_cache_write"])
        out["source_digest"] = calendar_update(cal, spec)
    elif out != original:
        out["source_digest"] = digest([mid, spec])
    return price_source(spec, out)


def fingerprint(pair, mid):
    d, b = pair
    rules = [
        (r["group"], r["speed"], r.get("tiered"), r["rates"], r["billing_mode"])
        for r in d["pricing"]["rules"]
        if r["model"] == mid
        and any(t["model"] == mid and t["group"] == r["group"] for t in d["routing"]["routes"])
    ]
    return digest(
        [
            b["official_prices"]["models"].get(mid),
            sorted(rules),
        ]
    )


def tracked(pair):
    # One-time enrollment, never repeated for an operator override or a new group.
    names = {
        r["model"]
        for r in pair[0]["routing"]["routes"]
        if r["enabled"] and "/" not in r["model"] and r["model"].split("-")[0] in FAMILIES
    }
    return {mid: fingerprint(pair, mid) for mid in sorted(names)}


def changes(pair, state, cfg, source, status):
    d, b = pair
    book = b["official_prices"]
    groups = {g["name"] for g in d["routing"]["groups"] if g["enabled"]}
    stats = {
        "verified": 0,
        "models": {},
        "unavailable": source["unavailable"],
        "partial": {},
    }
    status["official"] = stats
    result = []
    for mid, anchor in state["vendor"].items():
        if mid in cfg.get("exclude_models", []):
            continue
        routes = {r["group"]: r for r in d["routing"]["routes"] if r["model"] == mid}
        if not any(r["enabled"] for r in routes.values()):
            continue
        try:
            require(
                not b["price_drafts"]
                and mid not in book.get("follows", {})
                and mid not in book.get("follows", {}).values(),
                "operator_draft_or_link",
            )
            require(anchor == fingerprint(pair, mid), "operator_override")
            require(
                not any(
                    t["upstream_id"] in cfg.get("paused_channels", [])
                    for r in routes.values()
                    for t in r["targets"]
                ),
                "paused_channel",
            )
            spec = source["prices"].get(mid)
            require(spec, "no_official_quote")
            rules = [r for r in d["pricing"]["rules"] if r["model"] == mid and r["group"] in routes]
            require(
                len(rules) == len(routes)
                and {r["group"] for r in rules} == set(routes)
                and all(
                    r["speed"] == "standard"
                    and r["billing_mode"] == "tiered_decimal"
                    and r["speed_multiplier_ppm"] == 1000000
                    and not r.get("rounding")
                    and r["group_multiplier_ppm"] == book["group_multipliers_ppm"][r["group"]]
                    for r in rules
                ),
                "nonstandard_group",
            )
            original = book["models"].get(mid)
            if not original:
                require(
                    mid in ("kimi-k3.1-pro", "glm-5.3", "glm-5.3-flash", "qwen3.8-max"),
                    "custom_price",
                )
            basis = original or rules[0]
            require(all(r["tiered"] == basis["tiered"] for r in rules), "group_override")
            price = mapped(mid, basis, spec)
            stats["verified"] += 1
            stats["models"][mid] = spec["vendor"]
            if mid == "kimi-k3" and not basis["tiered"]["uses_cache_write"]:
                stats["partial"][mid] = ["cache_write", "cache_write_1h"]
            document_legacy = (
                cfg.get("document_legacy_prices", False)
                and mid in ("kimi-k3.1-pro", "glm-5.3", "glm-5.3-flash", "qwen3.8-max")
                and price["tiered"]["revision"] == 2
            )
            if price["tiered"] == basis["tiered"] and (original or not document_legacy):
                continue
            for r in rules:
                route = routes[r["group"]]
                visible = (
                    route["enabled"]
                    and r["group"] in groups
                    and any(t["enabled"] for t in route["targets"])
                )
                policy = dict(
                    kind="vendor",
                    group=r["group"],
                    multiplier_ppm=r["group_multiplier_ppm"],
                )
                result.append(
                    dict(
                        model=mid,
                        price=price,
                        refresh=True,
                        managed=False,
                        policy=policy,
                        rule_only=original is None and not document_legacy,
                        preserve_meter=document_legacy,
                        expect_projection=visible,
                    )
                )
        except (ArithmeticError, KeyError, TypeError, ValueError, IndexError) as e:
            status["held"].append(
                [
                    "vendor",
                    mid,
                    str(e) if isinstance(e, Hold) else "unsupported_contract",
                ]
            )
    return result
