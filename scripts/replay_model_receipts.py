#!/usr/bin/env python3
"""Recompute frozen text receipts. Stream anonymized rows from psql, emit totals only."""
import collections
from fractions import Fraction
from functools import lru_cache
import json
import sys

QUERY = """
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '60s';
WITH receipts AS (
    SELECT request_id, count(*) n, (jsonb_agg(detail->'usage'))->0 AS usage
    FROM core_charging.usage_events WHERE detail->>'kind'='final'
    GROUP BY request_id
)
SELECT jsonb_build_array(price, usage, settled, input_tokens, cached_tokens,
                         output_tokens, n)
FROM core_charging.requests r LEFT JOIN receipts ON r.id=request_id
WHERE state='settled' AND outcome='completed';
ROLLBACK;
"""


@lru_cache(maxsize=4096)
def factor(numerator, denominator):
    return Fraction(count(numerator), count(denominator))


def count(v):
    if type(v) is not int or v < 0:
        raise ValueError("invalid count")
    return v


def recompute(price, usage):
    if not set(price) <= {"model", "group", "version", "tiered", "input_per_million",
                          "cached_per_million", "output_per_million"}:
        raise ValueError("unsupported adjustment")
    total, cached, output = (count(usage[k]) for k in ("input", "cached", "output"))
    if cached > total:
        raise ValueError("invalid cache count")
    if "tiered" not in price:
        if price["group"] == "FREE" and all(price[key] == 0 for key in
                ("input_per_million", "cached_per_million", "output_per_million")):
            return 0
        raise ValueError("unsupported flat meter")
    p = price["tiered"]
    if set(p) - {"tariff", "group_multiplier_ppm", "speed_multiplier_ppm", "credits_per_usd",
                 "calendar", "input_semantics", "cache_creation_mode", "missing_cache_creation_is_zero"}:
        raise ValueError("unsupported tier adjustment")
    # Core has already selected the calendar branch in the frozen tariff.
    t = p["tariff"]
    rev = t["revision"]
    if t.get("calendar") or rev not in (1, 2, 3, 4):
        raise ValueError("unsupported tariff")
    if p["input_semantics"] not in ("inclusive", "anthropic_text"):
        raise ValueError("unexpected token semantics")
    anthropic = p["input_semantics"] == "anthropic_text"
    w = usage.get("cache_creation") or {}
    created = count(w.get("total", 0))
    five = w.get("five_minute")
    hour = w.get("one_hour")
    twelve = count(w.get("twelve_hour", 0))
    parts = sum(count(n) for n in (five, hour) if n is not None)
    if cached + created > total or parts > created or (rev != 4 and twelve) or twelve > created:
        raise ValueError("invalid partition")
    if rev == 1 and created or rev == 4 and (parts or anthropic):
        raise ValueError("unexpected write lifetime")
    if rev == 3 and created:
        if (p.get("cache_creation_mode") != "generic_remainder_v1"
                or w.get("cache_creation_mode") != p["cache_creation_mode"]
                or max(count(w["reported_total"]), parts) != created):
            raise ValueError("invalid normalized creation")
    elif rev == 2 and None not in (five, hour) and parts != created:
        raise ValueError("write split mismatch")
    if anthropic and rev == 2 and created:
        if five is None and hour is None:
            raise ValueError("missing write split")
        if hour is None:
            hour = created - count(five)
    if rev == 4 and created and "twelve_hour" not in w:
        raise ValueError("missing twelve-hour split")
    hour = count(hour or 0) if anthropic else 0
    prompt = total - (cached if anthropic or t["uses_cache_read"] else 0)
    prompt -= created if anthropic or t["uses_cache_write"] else 0
    tier = next(x for x in t["tiers"] if x.get("up_to_input_tokens") is None
                or total <= x["up_to_input_tokens"])
    amounts = {"input": prompt, "output": output, "cache_read": cached,
               "cache_write": count(created - hour - twelve),
               "cache_write_1h": hour, "cache_write_12h": twelve}
    raw = Fraction()
    for k, n in amounts.items():
        if n:
            raw += n * factor(**tier["rates"][k])
    credits = (raw * count(p["group_multiplier_ppm"]) * count(p["speed_multiplier_ppm"])
               * count(p["credits_per_usd"]) / 10**18)
    return max(1, int(credits + Fraction(1, 2))) if credits else 0


def replay(rows):
    summary = collections.Counter()
    for line in rows:
        price, usage, amount, inputs, cache, outputs, n = json.loads(line)
        summary["completed"] += 1
        if (n != 1 or not isinstance(usage, dict) or type(amount) is not int
                or [usage.get(k) for k in ("input", "cached", "output")] != [inputs, cache, outputs]):
            summary["receipt_conflicts"] += 1
            continue
        try:
            expected = recompute(price, usage)
        except (ValueError, KeyError, StopIteration, ZeroDivisionError, TypeError):
            summary["unsupported"] += 1
            continue
        summary["verified"] += 1
        summary["charged_credits"] += amount
        summary["expected_credits"] += expected
        if amount != expected:
            summary["mismatches"] += 1
            summary["absolute_delta"] += abs(amount - expected)
    return summary


if __name__ == "__main__":
    if sys.argv[1:] == ["--sql"]:
        print(QUERY)
    elif len(sys.argv) == 1:
        result = replay(sys.stdin)
        print(json.dumps(result, sort_keys=True))
        sys.exit(0 if result["completed"] and result["completed"] == result["verified"]
                 and not result["mismatches"] else 1)
    else:
        sys.exit("usage: replay_model_receipts.py [--sql]")
